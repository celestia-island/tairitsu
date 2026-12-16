//! WebGL host operations — the Rust face of the handwritten `webgl` WIT interface.
//!
//! Why this is a trait beside `CanvasOps` and not a `Platform` supertrait: the
//! canvas 2D path is universal (every host can draw a rectangle), WebGL is not —
//! an SSR or test platform has no GL at all. A consumer that needs it bounds on
//! `P: Platform + WebGLOps`; a platform without WebGL simply does not implement
//! this trait, and nothing fails open into a silent no-op default.
//!
//! Floats stay floats end to end (`f32`, GL's own width): the generated
//! `_domain-canvas.wit` maps `GLfloat` to `u64` (issue #216), which is why the
//! interface is handwritten (`packages/browser-worlds/wit/handwritten/webgl.wit`).
//! The op set is the initial subset: clear, compile + link a program, upload
//! vertex / index buffers, draw, read the framebuffer back.

use crate::platform::dom::DomOps;

/// Host-side WebGLRenderingContext / WebGL2RenderingContext.
pub type WebGLContext = u64;
/// Host-side WebGLShader, WebGLProgram, WebGLBuffer or WebGLUniformLocation.
pub type WebGLObject = u64;

/// Which context to ask a canvas for (canvas.getContext(kind)).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WebGLContextKind {
    /// The `webgl` context kind (a WebGL 1 context).
    Webgl,
    /// The `webgl2` context kind.
    Webgl2,
}

impl WebGLContextKind {
    /// The DOM string canvas.getContext takes.
    pub fn as_str(self) -> &'static str {
        match self {
            WebGLContextKind::Webgl => "webgl",
            WebGLContextKind::Webgl2 => "webgl2",
        }
    }

    /// The u8 the WIT op `webgl.get-context` takes for this kind (the interface
    /// carries it as a plain number, like every GL constant).
    pub fn as_u8(self) -> u8 {
        match self {
            WebGLContextKind::Webgl => Self::WIT_WEBGL,
            WebGLContextKind::Webgl2 => Self::WIT_WEBGL2,
        }
    }

    /// The WIT `get-context` kind value for `"webgl"`.
    pub const WIT_WEBGL: u8 = 0;
    /// The WIT `get-context` kind value for `"webgl2"`.
    pub const WIT_WEBGL2: u8 = 1;
}

/// The GL constants the subset takes as plain numbers, named once so a guest
/// does not hand-copy hex from the Khronos registry. Values are the WebGL ones
/// (WebGLRenderingContext properties) and are the same on a webgl2 context.
pub mod gl {
    // createShader(kind)
    pub const VERTEX_SHADER: u32 = 0x8B31;
    pub const FRAGMENT_SHADER: u32 = 0x8B30;
    // getShaderParameter / getProgramParameter(pname)
    pub const COMPILE_STATUS: u32 = 0x8B81;
    pub const LINK_STATUS: u32 = 0x8B82;
    // clear(mask)
    pub const COLOR_BUFFER_BIT: u32 = 0x4000;
    pub const DEPTH_BUFFER_BIT: u32 = 0x100;
    pub const STENCIL_BUFFER_BIT: u32 = 0x400;
    // bindBuffer / bufferData(target, usage)
    pub const ARRAY_BUFFER: u32 = 0x8892;
    pub const ELEMENT_ARRAY_BUFFER: u32 = 0x8893;
    pub const STATIC_DRAW: u32 = 0x88E4;
    pub const DYNAMIC_DRAW: u32 = 0x88E8;
    // drawArrays / drawElements(mode)
    pub const POINTS: u32 = 0x0;
    pub const LINES: u32 = 0x1;
    pub const LINE_STRIP: u32 = 0x3;
    pub const TRIANGLES: u32 = 0x4;
    pub const TRIANGLE_STRIP: u32 = 0x5;
    pub const TRIANGLE_FAN: u32 = 0x6;
    // drawElements(indexType)
    pub const UNSIGNED_SHORT: u32 = 0x1403;
    pub const UNSIGNED_INT: u32 = 0x1405;
    // getError()
    pub const NO_ERROR: u32 = 0;
}

/// WebGL operations, one method per WIT op of the 'webgl' interface.
///
/// Handles are opaque numbers minted by the host; the ctx of every op is a
/// context handle from webgl_get_context. A handle the host does not know
/// makes the host throw (it never silently draws nothing).
pub trait WebGLOps: DomOps {
    /// canvas.getContext(kind); None is the DOM's null (not a canvas, no WebGL
    /// on this machine, or a refused context).
    fn webgl_get_context(
        &self,
        element: &Self::Element,
        kind: WebGLContextKind,
    ) -> Option<WebGLContext>;

    /// clearColor(red, green, blue, alpha) — each channel 0.0..1.0, fractions kept.
    fn webgl_clear_color(&self, ctx: WebGLContext, red: f32, green: f32, blue: f32, alpha: f32);
    /// clear(mask).
    fn webgl_clear(&self, ctx: WebGLContext, mask: u32);
    /// viewport(x, y, width, height).
    fn webgl_viewport(&self, ctx: WebGLContext, x: i32, y: i32, width: i32, height: i32);
    /// getError() — 0 is gl::NO_ERROR; reading clears the error, as in the DOM.
    fn webgl_get_error(&self, ctx: WebGLContext) -> u32;
    /// isContextLost().
    fn webgl_is_context_lost(&self, ctx: WebGLContext) -> bool;

    /// createShader(kind) (gl::VERTEX_SHADER / gl::FRAGMENT_SHADER).
    fn webgl_create_shader(&self, ctx: WebGLContext, kind: u32) -> WebGLObject;
    /// shaderSource(shader, source).
    fn webgl_shader_source(&self, ctx: WebGLContext, shader: WebGLObject, source: &str);
    /// compileShader(shader).
    fn webgl_compile_shader(&self, ctx: WebGLContext, shader: WebGLObject);
    /// getShaderParameter(shader, pname) for a boolean parameter; None = the DOM
    /// answered null.
    fn webgl_get_shader_parameter(
        &self,
        ctx: WebGLContext,
        shader: WebGLObject,
        pname: u32,
    ) -> Option<bool>;
    /// getShaderInfoLog(shader); None = no log (not the same as an empty one).
    fn webgl_get_shader_info_log(&self, ctx: WebGLContext, shader: WebGLObject) -> Option<String>;
    /// deleteShader(shader).
    fn webgl_delete_shader(&self, ctx: WebGLContext, shader: WebGLObject);
    /// createProgram().
    fn webgl_create_program(&self, ctx: WebGLContext) -> WebGLObject;
    /// attachShader(program, shader).
    fn webgl_attach_shader(&self, ctx: WebGLContext, program: WebGLObject, shader: WebGLObject);
    /// linkProgram(program).
    fn webgl_link_program(&self, ctx: WebGLContext, program: WebGLObject);
    /// getProgramParameter(program, pname) for a boolean parameter; None = the
    /// DOM answered null.
    fn webgl_get_program_parameter(
        &self,
        ctx: WebGLContext,
        program: WebGLObject,
        pname: u32,
    ) -> Option<bool>;
    /// getProgramInfoLog(program).
    fn webgl_get_program_info_log(&self, ctx: WebGLContext, program: WebGLObject)
        -> Option<String>;
    /// useProgram(program).
    fn webgl_use_program(&self, ctx: WebGLContext, program: WebGLObject);
    /// deleteProgram(program).
    fn webgl_delete_program(&self, ctx: WebGLContext, program: WebGLObject);
    /// getAttribLocation(program, name): -1 when the linked program has no such
    /// active attribute.
    fn webgl_get_attrib_location(&self, ctx: WebGLContext, program: WebGLObject, name: &str)
        -> i32;
    /// getUniformLocation(program, name); None when the location does not exist.
    fn webgl_get_uniform_location(
        &self,
        ctx: WebGLContext,
        program: WebGLObject,
        name: &str,
    ) -> Option<WebGLObject>;

    /// createBuffer().
    fn webgl_create_buffer(&self, ctx: WebGLContext) -> WebGLObject;
    /// bindBuffer(target, buffer).
    fn webgl_bind_buffer(&self, ctx: WebGLContext, target: u32, buffer: WebGLObject);
    /// bufferData(target, Float32Array(data), usage).
    fn webgl_buffer_data_f32(&self, ctx: WebGLContext, target: u32, data: &[f32], usage: u32);
    /// bufferData(target, Uint16Array(data), usage).
    fn webgl_buffer_data_u16(&self, ctx: WebGLContext, target: u32, data: &[u16], usage: u32);
    /// enableVertexAttribArray(index).
    fn webgl_enable_vertex_attrib_array(&self, ctx: WebGLContext, index: u32);
    /// vertexAttribPointer(index, size, normalized, stride, offset) for a FLOAT
    /// attribute.
    fn webgl_vertex_attrib_pointer(
        &self,
        ctx: WebGLContext,
        index: u32,
        size: u32,
        normalized: bool,
        stride: u32,
        offset: u32,
    );

    /// uniform1f(location, x).
    fn webgl_uniform_1f(&self, ctx: WebGLContext, location: WebGLObject, x: f32);
    /// uniform2f(location, x, y).
    fn webgl_uniform_2f(&self, ctx: WebGLContext, location: WebGLObject, x: f32, y: f32);
    /// uniform3f(location, x, y, z).
    fn webgl_uniform_3f(&self, ctx: WebGLContext, location: WebGLObject, x: f32, y: f32, z: f32);
    /// uniform4f(location, x, y, z, w).
    fn webgl_uniform_4f(
        &self,
        ctx: WebGLContext,
        location: WebGLObject,
        x: f32,
        y: f32,
        z: f32,
        w: f32,
    );
    /// uniform1i(location, x) — samplers and integer uniforms.
    fn webgl_uniform_1i(&self, ctx: WebGLContext, location: WebGLObject, x: i32);
    /// drawArrays(mode, first, count).
    fn webgl_draw_arrays(&self, ctx: WebGLContext, mode: u32, first: i32, count: i32);
    /// drawElements(mode, count, indexType, offset).
    fn webgl_draw_elements(
        &self,
        ctx: WebGLContext,
        mode: u32,
        count: i32,
        index_type: u32,
        offset: i32,
    );

    /// readPixels(x, y, width, height, RGBA, UNSIGNED_BYTE): width * height * 4
    /// bytes, bottom-up row order as GL defines it.
    fn webgl_read_pixels_rgba_u8(
        &self,
        ctx: WebGLContext,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
    ) -> Vec<u8>;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The values the DOM exposes on a `WebGLRenderingContext` (Khronos registry),
    /// pinned so a typo in the table cannot reach a guest as a wrong GL call.
    #[test]
    fn gl_constants_match_the_khronos_registry() {
        assert_eq!(gl::VERTEX_SHADER, 0x8B31);
        assert_eq!(gl::FRAGMENT_SHADER, 0x8B30);
        assert_eq!(gl::COMPILE_STATUS, 0x8B81);
        assert_eq!(gl::LINK_STATUS, 0x8B82);
        assert_eq!(gl::COLOR_BUFFER_BIT, 0x4000);
        assert_eq!(gl::DEPTH_BUFFER_BIT, 0x0100);
        assert_eq!(gl::STENCIL_BUFFER_BIT, 0x0400);
        assert_eq!(gl::ARRAY_BUFFER, 0x8892);
        assert_eq!(gl::ELEMENT_ARRAY_BUFFER, 0x8893);
        assert_eq!(gl::STATIC_DRAW, 0x88E4);
        assert_eq!(gl::DYNAMIC_DRAW, 0x88E8);
        assert_eq!(gl::TRIANGLES, 0x0004);
        assert_eq!(gl::TRIANGLE_STRIP, 0x0005);
        assert_eq!(gl::UNSIGNED_SHORT, 0x1403);
        assert_eq!(gl::UNSIGNED_INT, 0x1405);
        assert_eq!(gl::NO_ERROR, 0);
        // The primitive modes are the GL enum block, contiguous where GL has them so.
        assert_eq!(gl::POINTS, 0);
        assert_eq!(gl::LINES, 1);
        assert_eq!(gl::LINE_STRIP, 3);
        assert_eq!(gl::TRIANGLE_FAN, 6);
    }

    /// The context kind crosses the WIT as the u8 the interface documents, and the
    /// DOM string the host asks the canvas for is the other face of the same value.
    #[test]
    fn context_kind_crosses_as_the_documented_u8_and_dom_string() {
        assert_eq!(WebGLContextKind::Webgl.as_u8(), WebGLContextKind::WIT_WEBGL);
        assert_eq!(
            WebGLContextKind::Webgl2.as_u8(),
            WebGLContextKind::WIT_WEBGL2
        );
        assert_eq!(WebGLContextKind::WIT_WEBGL, 0);
        assert_eq!(WebGLContextKind::WIT_WEBGL2, 1);
        assert_eq!(WebGLContextKind::Webgl.as_str(), "webgl");
        assert_eq!(WebGLContextKind::Webgl2.as_str(), "webgl2");
        assert_ne!(
            WebGLContextKind::Webgl.as_u8(),
            WebGLContextKind::Webgl2.as_u8(),
            "two kinds, two numbers — the host tells them apart by this byte"
        );
    }
}
