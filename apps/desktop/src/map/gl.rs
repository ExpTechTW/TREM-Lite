//! What the map asks of OpenGL: a few small programs, the tiles on the GPU,
//! and a canvas for everything that changes from one frame to the next.
//!
//! Colours are premultiplied sRGB, blended as they are, as a browser does it.
//! Positions are in physical pixels from the top left.

use std::ops::Range;
use std::sync::Arc;

use egui_glow::ShaderVersion;
use glow::HasContext as _;

use super::icons;
use super::mesh::{TileMesh, EXTRUDE};
use super::terrain::Picture;

pub type Color = [f32; 4];

/// `0xRRGGBB` at an opacity.
pub fn color(rgb: u32, opacity: f32) -> Color {
    let part = |shift: u32| ((rgb >> shift) & 0xff) as f32 / 255.0 * opacity;
    [part(16), part(8), part(0), opacity]
}

/// Where a tile's points go: pixels = `offset` + point × `scale`.
#[derive(Clone, Copy)]
pub struct Placed {
    pub offset: [f32; 2],
    pub scale: f32,
}

/// A corner of something on the canvas. The shape fades out over the pixel
/// where `from` is `reach` away from 0: `from` runs across a line, or out from
/// a circle's middle. For an icon, `from` is a place in the picture and `reach`
/// which picture.
#[repr(C)]
#[derive(Clone, Copy)]
struct Corner {
    at: [f32; 2],
    from: [f32; 2],
    reach: f32,
    color: [u8; 4],
}

const TILE_VERTEX: &str = "
uniform vec2 u_size, u_offset;
uniform float u_scale;
in vec2 a_at;
out vec2 v_at;
void main() {
    v_at = a_at;
    vec2 at = (u_offset + a_at * u_scale) / u_size * 2.0 - 1.0;
    gl_Position = vec4(at.x, -at.y, 0.0, 1.0);
}";

const FILL_FRAGMENT: &str = "
uniform vec4 u_color;
in vec2 v_at;
out vec4 color;
void main() { color = u_color; }";

const PICTURE_FRAGMENT: &str = "
uniform sampler2D u_picture;
in vec2 v_at;
out vec4 color;
void main() { color = texture(u_picture, v_at); }";

const LINE_VERTEX: &str = "
uniform vec2 u_size, u_offset;
uniform float u_scale, u_reach, u_extrude;
in vec2 a_at, a_extrude, a_side;
out float v_across;
void main() {
    float reach = u_reach + 0.5;
    v_across = a_side.x * reach;
    vec2 at = u_offset + a_at * u_scale + a_extrude / u_extrude * reach;
    at = at / u_size * 2.0 - 1.0;
    gl_Position = vec4(at.x, -at.y, 0.0, 1.0);
}";

const LINE_FRAGMENT: &str = "
uniform vec4 u_color;
uniform float u_reach;
in float v_across;
out vec4 color;
void main() { color = u_color * clamp(u_reach + 0.5 - abs(v_across), 0.0, 1.0); }";

const CANVAS_VERTEX: &str = "
uniform vec2 u_size;
in vec2 a_at, a_from;
in float a_reach;
in vec4 a_color;
out vec2 v_from;
out float v_reach;
out vec4 v_color;
void main() {
    v_from = a_from;
    v_reach = a_reach;
    v_color = a_color;
    vec2 at = a_at / u_size * 2.0 - 1.0;
    gl_Position = vec4(at.x, -at.y, 0.0, 1.0);
}";

const SHAPE_FRAGMENT: &str = "
in vec2 v_from;
in float v_reach;
in vec4 v_color;
out vec4 color;
void main() { color = v_color * clamp(v_reach + 0.5 - length(v_from), 0.0, 1.0); }";

const ICON_FRAGMENT: &str = "
uniform sampler2DArray u_icons;
in vec2 v_from;
in float v_reach;
in vec4 v_color;
out vec4 color;
void main() { color = texture(u_icons, vec3(v_from, floor(v_reach + 0.5))) * v_color.a; }";

struct Program {
    program: glow::Program,
}

impl Program {
    fn new(
        gl: &glow::Context,
        header: &str,
        vertex: &str,
        fragment: &str,
        attributes: &[&str],
    ) -> Result<Self, String> {
        // SAFETY: the context is current on this thread, as for every call here.
        unsafe {
            let program = gl.create_program()?;
            let mut shaders = Vec::new();
            for (kind, source) in [
                (glow::VERTEX_SHADER, vertex),
                (glow::FRAGMENT_SHADER, fragment),
            ] {
                let shader = gl.create_shader(kind)?;
                gl.shader_source(shader, &format!("{header}{source}"));
                gl.compile_shader(shader);
                if !gl.get_shader_compile_status(shader) {
                    return Err(gl.get_shader_info_log(shader));
                }
                gl.attach_shader(program, shader);
                shaders.push(shader);
            }
            for (n, name) in attributes.iter().enumerate() {
                gl.bind_attrib_location(program, n as u32, name);
            }
            gl.link_program(program);
            if !gl.get_program_link_status(program) {
                return Err(gl.get_program_info_log(program));
            }
            for shader in shaders {
                gl.detach_shader(program, shader);
                gl.delete_shader(shader);
            }
            Ok(Self { program })
        }
    }

    fn floats(&self, gl: &glow::Context, name: &str, value: &[f32]) {
        // SAFETY: as above; the program is in use.
        unsafe {
            let at = gl.get_uniform_location(self.program, name);
            match value {
                [a] => gl.uniform_1_f32(at.as_ref(), *a),
                [a, b] => gl.uniform_2_f32(at.as_ref(), *a, *b),
                _ => gl.uniform_4_f32_slice(at.as_ref(), value),
            }
        }
    }
}

/// A tile's triangles and lines on the GPU.
pub struct GpuTile {
    fills: glow::VertexArray,
    lines: glow::VertexArray,
    buffers: Vec<glow::Buffer>,
    pub global: Range<u32>,
    pub county: Range<u32>,
    pub towns: Vec<(u32, Range<u32>)>,
    pub town_lines: Range<u32>,
    pub county_lines: Range<u32>,
}

pub struct GpuPicture(glow::Texture);

pub struct Painter {
    gl: Arc<glow::Context>,
    fill: Program,
    picture: Program,
    line: Program,
    shape: Program,
    icon: Program,
    /// The unit square, for pictures.
    square: glow::VertexArray,
    canvas: (glow::VertexArray, glow::Buffer),
    icons: glow::Texture,
    corners: Vec<Corner>,
    size: [f32; 2],
}

fn bytes<T: Copy>(of: &[T]) -> &[u8] {
    // SAFETY: only ever plain numbers without padding (LinePoint, Corner,
    // arrays of integers), any byte of which is a valid u8.
    unsafe { std::slice::from_raw_parts(of.as_ptr().cast(), std::mem::size_of_val(of)) }
}

impl Painter {
    pub fn new(gl: Arc<glow::Context>) -> Result<Self, String> {
        let version = ShaderVersion::get(&gl);
        let header = match version {
            ShaderVersion::Gl140 => "#version 140\n",
            ShaderVersion::Es300 => {
                "#version 300 es\nprecision highp float;\nprecision highp sampler2DArray;\n"
            }
            _ => return Err("這台電腦的 OpenGL 太舊，地圖需要 3.1（或 ES 3.0）以上".into()),
        };
        let program = |vertex, fragment, attributes: &[&str]| {
            Program::new(&gl, header, vertex, fragment, attributes)
        };
        let corner = ["a_at", "a_from", "a_reach", "a_color"];
        let fill = program(TILE_VERTEX, FILL_FRAGMENT, &["a_at"])?;
        let picture = program(TILE_VERTEX, PICTURE_FRAGMENT, &["a_at"])?;
        let line = program(LINE_VERTEX, LINE_FRAGMENT, &["a_at", "a_extrude", "a_side"])?;
        let shape = program(CANVAS_VERTEX, SHAPE_FRAGMENT, &corner)?;
        let icon = program(CANVAS_VERTEX, ICON_FRAGMENT, &corner)?;

        // SAFETY: the context is current on this thread.
        let (square, canvas, icons) = unsafe {
            let square = gl.create_vertex_array()?;
            gl.bind_vertex_array(Some(square));
            let corners = gl.create_buffer()?;
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(corners));
            let unit = [0.0f32, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 1.0];
            gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, bytes(&unit), glow::STATIC_DRAW);
            gl.enable_vertex_attrib_array(0);
            gl.vertex_attrib_pointer_f32(0, 2, glow::FLOAT, false, 0, 0);

            let array = gl.create_vertex_array()?;
            gl.bind_vertex_array(Some(array));
            let buffer = gl.create_buffer()?;
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(buffer));
            let stride = std::mem::size_of::<Corner>() as i32;
            for (n, count, at) in [(0, 2, 0), (1, 2, 8), (2, 1, 16)] {
                gl.enable_vertex_attrib_array(n);
                gl.vertex_attrib_pointer_f32(n, count, glow::FLOAT, false, stride, at);
            }
            gl.enable_vertex_attrib_array(3);
            gl.vertex_attrib_pointer_f32(3, 4, glow::UNSIGNED_BYTE, true, stride, 20);
            gl.bind_vertex_array(None);

            let (width, count, pixels) = icons::pictures()?;
            let icons = gl.create_texture()?;
            gl.bind_texture(glow::TEXTURE_2D_ARRAY, Some(icons));
            gl.tex_image_3d(
                glow::TEXTURE_2D_ARRAY,
                0,
                glow::RGBA8 as i32,
                width as i32,
                width as i32,
                count as i32,
                0,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(Some(&pixels)),
            );
            gl.generate_mipmap(glow::TEXTURE_2D_ARRAY);
            clamp(
                &gl,
                glow::TEXTURE_2D_ARRAY,
                glow::LINEAR_MIPMAP_LINEAR as i32,
            );
            (square, (array, buffer), icons)
        };
        Ok(Self {
            fill,
            picture,
            line,
            shape,
            icon,
            square,
            canvas,
            icons,
            corners: Vec::new(),
            size: [1.0, 1.0],
            gl,
        })
    }

    // ─── tiles ──────────────────────────────────────────────────────────────

    pub fn upload(&self, mesh: TileMesh) -> GpuTile {
        let gl = &self.gl;
        // SAFETY: the context is current; the pointers match LinePoint and
        // [i16; 2].
        unsafe {
            let array = |points: &[u8], indices: &[u32]| {
                let array = gl.create_vertex_array().expect("out of GPU memory");
                gl.bind_vertex_array(Some(array));
                let buffers = [(); 2].map(|()| gl.create_buffer().expect("out of GPU memory"));
                gl.bind_buffer(glow::ARRAY_BUFFER, Some(buffers[0]));
                gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, points, glow::STATIC_DRAW);
                gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(buffers[1]));
                let indices = bytes(indices);
                gl.buffer_data_u8_slice(glow::ELEMENT_ARRAY_BUFFER, indices, glow::STATIC_DRAW);
                (array, buffers)
            };
            let (fills, mut buffers) = {
                let (array, buffers) = array(bytes(&mesh.fill_points), &mesh.fill_indices);
                gl.enable_vertex_attrib_array(0);
                gl.vertex_attrib_pointer_f32(0, 2, glow::SHORT, false, 4, 0);
                (array, buffers.to_vec())
            };
            let (lines, more) = array(bytes(&mesh.line_points), &mesh.line_indices);
            for (n, at) in [(0, 0), (1, 4), (2, 8)] {
                gl.enable_vertex_attrib_array(n);
                gl.vertex_attrib_pointer_f32(n, 2, glow::SHORT, false, 12, at);
            }
            gl.bind_vertex_array(None);
            buffers.extend(more);
            GpuTile {
                fills,
                lines,
                buffers,
                global: mesh.global,
                county: mesh.county,
                towns: mesh.towns,
                town_lines: mesh.town_lines,
                county_lines: mesh.county_lines,
            }
        }
    }

    pub fn drop_tile(&self, tile: GpuTile) {
        // SAFETY: the context is current, and the tile is not used again.
        unsafe {
            self.gl.delete_vertex_array(tile.fills);
            self.gl.delete_vertex_array(tile.lines);
            for buffer in tile.buffers {
                self.gl.delete_buffer(buffer);
            }
        }
    }

    pub fn upload_picture(&self, picture: Picture) -> GpuPicture {
        let gl = &self.gl;
        // SAFETY: the context is current, and `pixels` is size² RGBA.
        unsafe {
            let texture = gl.create_texture().expect("out of GPU memory");
            gl.bind_texture(glow::TEXTURE_2D, Some(texture));
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::RGBA8 as i32,
                picture.size as i32,
                picture.size as i32,
                0,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(Some(&picture.pixels)),
            );
            clamp(gl, glow::TEXTURE_2D, glow::LINEAR as i32);
            GpuPicture(texture)
        }
    }

    pub fn drop_picture(&self, picture: GpuPicture) {
        // SAFETY: the context is current, and the picture is not used again.
        unsafe { self.gl.delete_texture(picture.0) };
    }

    // ─── a frame ────────────────────────────────────────────────────────────

    /// Start a frame of `size` physical pixels on `background`.
    pub fn begin(&mut self, size: [u32; 2], background: Color) {
        self.size = size.map(|v| v.max(1) as f32);
        let gl = &self.gl;
        let [r, g, b, a] = background;
        // SAFETY: the context is current.
        unsafe {
            gl.viewport(0, 0, size[0] as i32, size[1] as i32);
            gl.disable(glow::SCISSOR_TEST);
            gl.disable(glow::DEPTH_TEST);
            gl.disable(glow::CULL_FACE);
            gl.color_mask(true, true, true, true);
            gl.clear_color(r, g, b, a);
            gl.clear(glow::COLOR_BUFFER_BIT);
            gl.enable(glow::BLEND);
            gl.blend_equation(glow::FUNC_ADD);
            gl.blend_func(glow::ONE, glow::ONE_MINUS_SRC_ALPHA);
            gl.active_texture(glow::TEXTURE0);
        }
    }

    /// Leave the context as other drawing expects it.
    pub fn end(&self) {
        // SAFETY: the context is current.
        unsafe {
            self.gl.disable(glow::SCISSOR_TEST);
            self.gl.bind_vertex_array(None);
            self.gl.use_program(None);
        }
    }

    /// Draw only between these corners, in pixels from the top left.
    pub fn within(&self, low: [f32; 2], high: [f32; 2]) {
        // Rounded the same way on both sides of a border, so that neighbours
        // neither overlap nor leave a gap.
        let [l, t] = low.map(|v| v.round() as i32);
        let [r, b] = high.map(|v| v.round() as i32);
        let height = self.size[1] as i32;
        // SAFETY: the context is current.
        unsafe {
            self.gl.enable(glow::SCISSOR_TEST);
            self.gl
                .scissor(l, height - b, (r - l).max(0), (b - t).max(0));
        }
    }

    pub fn anywhere(&self) {
        // SAFETY: the context is current.
        unsafe { self.gl.disable(glow::SCISSOR_TEST) };
    }

    fn start(&self, program: &Program, placed: Option<Placed>) {
        // SAFETY: the context is current.
        unsafe { self.gl.use_program(Some(program.program)) };
        program.floats(&self.gl, "u_size", &self.size);
        if let Some(placed) = placed {
            program.floats(&self.gl, "u_offset", &placed.offset);
            program.floats(&self.gl, "u_scale", &[placed.scale]);
        }
    }

    fn triangles(&self, array: glow::VertexArray, range: &Range<u32>) {
        // SAFETY: the context is current, and the range is the mesh's own.
        unsafe {
            self.gl.bind_vertex_array(Some(array));
            let (count, at) = (range.len() as i32, range.start as i32 * 4);
            self.gl
                .draw_elements(glow::TRIANGLES, count, glow::UNSIGNED_INT, at);
        }
    }

    pub fn fill(&self, tile: &GpuTile, placed: Placed, range: &Range<u32>, color: Color) {
        if !range.is_empty() {
            self.start(&self.fill, Some(placed));
            self.fill.floats(&self.gl, "u_color", &color);
            self.triangles(tile.fills, range);
        }
    }

    /// Lines `width` pixels wide.
    pub fn lines(
        &self,
        tile: &GpuTile,
        placed: Placed,
        range: &Range<u32>,
        width: f32,
        color: Color,
    ) {
        if !range.is_empty() {
            self.start(&self.line, Some(placed));
            self.line.floats(&self.gl, "u_color", &color);
            self.line.floats(&self.gl, "u_reach", &[width / 2.0]);
            self.line.floats(&self.gl, "u_extrude", &[EXTRUDE]);
            self.triangles(tile.lines, range);
        }
    }

    pub fn picture(&self, picture: &GpuPicture, placed: Placed) {
        self.start(&self.picture, Some(placed));
        // SAFETY: the context is current.
        unsafe {
            self.gl.bind_texture(glow::TEXTURE_2D, Some(picture.0));
            self.gl.bind_vertex_array(Some(self.square));
            self.gl.draw_arrays(glow::TRIANGLE_STRIP, 0, 4);
        }
    }

    // ─── the canvas ─────────────────────────────────────────────────────────

    fn corner(&mut self, at: [f32; 2], from: [f32; 2], reach: f32, color: Color) {
        self.corners.push(Corner {
            at,
            from,
            reach,
            color: color.map(|v| (v * 255.0 + 0.5) as u8),
        });
    }

    fn square(&mut self, at: [f32; 2], half: f32, from: f32, reach: f32, color: Color) {
        for (x, y) in [(0, 0), (1, 0), (0, 1), (0, 1), (1, 0), (1, 1)] {
            let side = [x, y].map(|v| v as f32 * 2.0 - 1.0);
            let corner = [at[0] + side[0] * half, at[1] + side[1] * half];
            // A circle is measured from its middle, a picture from its corner.
            let from = if from > 0.0 {
                side.map(|v| v * from)
            } else {
                [x as f32, y as f32]
            };
            self.corner(corner, from, reach, color);
        }
    }

    pub fn circle(&mut self, at: [f32; 2], radius: f32, color: Color) {
        let half = radius + 1.0;
        self.square(at, half, half, radius, color);
    }

    /// An icon, `width` pixels across.
    pub fn icon(&mut self, at: [f32; 2], icon: usize, width: f32, opacity: f32) {
        self.square(at, width / 2.0, 0.0, icon as f32, [0.0, 0.0, 0.0, opacity]);
    }

    /// The inside of a ring that bulges everywhere, as a wavefront does.
    pub fn disc(&mut self, ring: &[[f32; 2]], color: Color) {
        for n in 2..ring.len() {
            for at in [ring[0], ring[n - 1], ring[n]] {
                self.corner(at, [0.0, 0.0], 1.0, color);
            }
        }
    }

    /// A closed line through these points, `width` pixels wide.
    pub fn ring(&mut self, points: &[[f32; 2]], width: f32, color: Color) {
        let count = points.len();
        if count < 2 {
            return;
        }
        let normal = |n: usize| {
            let (a, b) = (points[n % count], points[(n + 1) % count]);
            let d = [b[0] - a[0], b[1] - a[1]];
            let length = d[0].hypot(d[1]).max(1e-6);
            [-d[1] / length, d[0] / length]
        };
        let reach = width / 2.0;
        let edge = reach + 1.0;
        let sides: Vec<[[f32; 2]; 2]> = (0..count)
            .map(|n| {
                let (before, after) = (normal(n + count - 1), normal(n));
                let sum = [before[0] + after[0], before[1] + after[1]];
                let length = sum[0].hypot(sum[1]);
                let miter = (2.0 / length.max(1.0)) / length.max(1e-6) * edge;
                let [x, y] = points[n];
                [-1.0, 1.0].map(|side| [x + sum[0] * miter * side, y + sum[1] * miter * side])
            })
            .collect();
        for n in 0..count {
            let (a, b) = (sides[n], sides[(n + 1) % count]);
            for (at, side) in [
                (a[0], -edge),
                (a[1], edge),
                (b[0], -edge),
                (b[0], -edge),
                (a[1], edge),
                (b[1], edge),
            ] {
                self.corner(at, [side, 0.0], reach, color);
            }
        }
    }

    /// Draw the shapes put on the canvas since the last time.
    pub fn shapes(&mut self) {
        self.start(&self.shape, None);
        self.flush();
    }

    /// Draw the icons put on the canvas since the last time.
    pub fn draw_icons(&mut self) {
        self.start(&self.icon, None);
        // SAFETY: the context is current.
        unsafe {
            self.gl
                .bind_texture(glow::TEXTURE_2D_ARRAY, Some(self.icons));
        }
        self.flush();
    }

    fn flush(&mut self) {
        if self.corners.is_empty() {
            return;
        }
        let gl = &self.gl;
        // SAFETY: the context is current; the array's pointers match Corner.
        unsafe {
            gl.bind_vertex_array(Some(self.canvas.0));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.canvas.1));
            let data = bytes(&self.corners);
            gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, data, glow::STREAM_DRAW);
            gl.draw_arrays(glow::TRIANGLES, 0, self.corners.len() as i32);
        }
        self.corners.clear();
    }
}

fn clamp(gl: &glow::Context, target: u32, shrink: i32) {
    let edge = glow::CLAMP_TO_EDGE as i32;
    // SAFETY: the context is current, with a texture bound to `target`.
    unsafe {
        gl.tex_parameter_i32(target, glow::TEXTURE_WRAP_S, edge);
        gl.tex_parameter_i32(target, glow::TEXTURE_WRAP_T, edge);
        gl.tex_parameter_i32(target, glow::TEXTURE_MIN_FILTER, shrink);
        gl.tex_parameter_i32(target, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
    }
}
