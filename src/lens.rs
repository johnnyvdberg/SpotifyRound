//! What the two eyepiece scenes, the [observatory](crate::observatory) and the
//! [microscope](crate::microscope), share: each is one fragment shader over a
//! full-screen triangle, fed by one uniform block the CPU fills every frame,
//! drawn into a small ring of textures that Slint samples directly.
//!
//! Neither scene has maps to upload: everything is worked out per pixel from
//! the uniforms, so a frame is one buffer write and one draw. The field of
//! view is round by nature, an eyepiece's field stop, so the round panel *is*
//! the instrument and nothing is cut off at its rim; and only the round panel
//! is shaded, a polygon round it, its corners cleared to the window's colour.
//! A scene may draw with one of several pipelines (`variants`), each its
//! shader specialised by override constants to what the frame shows, and may
//! bake what stays put over a while into a texture (`bake`) the frame then
//! samples. Both shaders start with `shaders/lens/prelude.wgsl`: the
//! polygon, hashes and value noise, the field stop and the encode.

use std::path::Path;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use anyhow::Result;
use slint::wgpu_30::wgpu;

use crate::gpu::Graphics;

/// How long to wait for a bake to be drawn and read back before giving up on
/// keeping it.
const READ_BACK: Duration = Duration::from_secs(10);

/// Size of the rendered frame: the panel's, drawn 1:1.
pub const SIZE: u32 = 1080;
/// Render targets in the ring, as for every scene.
const SLOTS: usize = crate::visuals::SLOTS;
/// Triangles in the polygon round the field (`vs_main`).
const SIDES: u32 = 16;
/// What a baked layer is kept in: linear light, soft or bright.
const BAKE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth16Unorm;

/// `OUTSIDE` in `prelude.wgsl` as `encode` writes it: what the corners
/// outside the polygon are cleared to.
fn outside() -> wgpu::Color {
    let channel = |linear: f64| (1.0 - (-linear * 1.15).exp()).powf(1.0 / 2.2);
    wgpu::Color {
        r: channel(0.0021),
        g: channel(0.0021),
        b: channel(0.0030),
        a: 1.0,
    }
}

/// What a scene bakes: a texture of `size`, and its parts, each drawn by
/// its own entry point (named `fs_bake_*`) into its own rectangle (x, y,
/// width, height in texels), when the scene asks ([`Lens::bake`]). `tile`, if
/// it has one, is a part's number and the rectangle of it that repeats: baked,
/// it is copied to a texture of its own, read at binding 4 through the
/// repeating sampler at 6, so no pixel works out where the tile wraps.
pub struct Baking<'a> {
    pub size: [u32; 2],
    pub parts: &'a [(&'a str, [u32; 4])],
    pub tile: Option<(usize, [u32; 4])>,
    /// Likewise a part, and its rectangle, that the other parts read at
    /// binding 4 while they are baked; what lies there is baked over it.
    pub source: Option<(usize, [u32; 4])>,
    /// The width and height of what [`Lens::bake_beside`] draws at once, at the
    /// most, if the scene uses it.
    pub beside: Option<[u32; 2]>,
}

/// A layer a scene draws each frame before the frame itself, which the
/// frame then reads at binding 3: small shapes (`kinds`, each a vertex
/// and a fragment entry point) drawn as instanced quads
/// over transparent, premultiplied, so each costs pixels only where it is
/// ([`Lens::render_shot`]).
pub struct Layering<'a> {
    pub kinds: &'a [(&'a str, &'a str)],
    /// Those of them too soft to need every pixel, which are drawn half as
    /// large, each way, into a layer of their own (`SOFT`, 2 in their
    /// shaders); and the kind that reads that at binding 3 and lays it in the
    /// layer.
    pub soft: Option<(&'a [usize], usize)>,
    /// How high besides [`SIZE`] the layer may be: clearing and keeping all of
    /// it takes the GPU a fifth of a frame, and what is in it is mostly low
    /// ([`Shot::band`]).
    pub heights: &'a [u32],
}

/// What of a scene moves so slowly that it is drawn ahead, a slice a frame:
/// `entry`, one pipeline for each of `variants`, into a texture of `size`
/// that the frame reads at binding 5, `slices` columns of it
/// one after another ([`Shot::ahead`]).
pub struct Ahead<'a> {
    pub entry: &'a str,
    pub variants: &'a [&'a [(&'a str, f64)]],
    pub size: [u32; 2],
    pub slices: u32,
    /// Its last rows, and the entry points of what may be drawn there
    /// instead, one of them or none ([`Drawing::below`]).
    pub rows: u32,
    pub below: &'a [&'a str],
}

/// What of it a frame draws ([`Shot::ahead`]).
#[derive(Clone, Copy)]
pub struct Drawing {
    /// The variant.
    pub variant: usize,
    /// The slice, or all of it.
    pub slice: Option<u32>,
    /// Which of `Ahead::below`, if any, is in its last rows.
    pub below: Option<usize>,
    /// Which part of those rows, of how many as high as each other, is drawn
    /// this time; the others stay as they were. `(0, 1)`: all of them.
    pub part: (u32, u32),
}

struct Slices {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    /// A slice is drawn here, then copied to its place: drawn there, the
    /// GPU would load and store all the rest with it.
    slice: wgpu::Texture,
    slice_view: wgpu::TextureView,
    pipelines: Vec<wgpu::RenderPipeline>,
    rows: u32,
    below: Vec<wgpu::RenderPipeline>,
    /// Binds a stand-in for the texture itself.
    group: wgpu::BindGroup,
}

/// What is drawn over the frame, in its pass: small quads, instanced
/// (`vertex`), each redoing the frame's pixels where something on the glass
/// changes them, or laid over them by its alpha (`blend`), so no other pixel
/// pays for looking. One pipeline.
pub struct Overlay<'a> {
    pub vertex: &'a str,
    pub entry: &'a str,
    pub blend: bool,
    /// For a frame with a depth, whether it hides what is drawn after it and
    /// lies deeper (its vertices' depth, 0 the nearest to 1), which then costs
    /// nothing. A frame's overlays all have this, or none.
    pub hides: Option<bool>,
    pub constants: &'a [(&'a str, f64)],
}

/// What to draw a frame with: the frame's pipeline, the layer's shapes (a
/// kind and its instances each), the overlays' with how many of their quads,
/// one over another, and the pipeline to
/// draw ahead with, with the slice to draw, or none for all of it.
#[derive(Clone, Copy, Default)]
pub struct Shot<'a> {
    pub variant: Option<usize>,
    pub shapes: &'a [(usize, std::ops::Range<u32>)],
    pub over: &'a [(usize, u32)],
    pub ahead: Option<Drawing>,
    /// The first of the frame's rows that the layer holds, and how many: one of
    /// [`Layering::heights`]. Or all.
    pub band: Option<[u32; 2]>,
}

struct Layer {
    view: wgpu::TextureView,
    /// Likewise, for a part of the frame: how high each is, and what the frame
    /// reads it by.
    parts: Vec<(u32, wgpu::TextureView, wgpu::BindGroup)>,
    /// One a kind.
    pipelines: Vec<wgpu::RenderPipeline>,
    /// Binds a stand-in for the layer, which cannot be read while it is
    /// drawn into.
    group: wgpu::BindGroup,
    soft: Option<Soft>,
    /// Whether it was left clear, so a frame with nothing in it need not
    /// clear it again.
    clear: std::cell::Cell<bool>,
}

/// Its soft shapes' ([`Layering::soft`]).
struct Soft {
    view: wgpu::TextureView,
    kinds: Vec<usize>,
    /// The kind that lays them, and what it reads them by.
    laid: usize,
    group: wgpu::BindGroup,
}

/// The repeating part's texture and its smaller copies, each half the last:
/// read where it is far off, so neighbouring pixels read texels near each
/// other, which the GPU has at hand.
const TILE_LEVELS: u32 = 5;

/// Draws each level of `texture` after the first from the one before it. Its
/// pipeline is made for it each time: a tile is baked once.
fn shrink(gpu: &Graphics, encoder: &mut wgpu::CommandEncoder, texture: &wgpu::Texture) {
    let device = &gpu.device;
    let label = Some("lens tile, smaller");
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label,
        source: wgpu::ShaderSource::Wgsl(SHRINK.into()),
    });
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label,
        layout: None,
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vs"),
            buffers: &[],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fs"),
            targets: &[Some(texture.format().into())],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        multiview_mask: None,
        cache: gpu.pipeline_cache(),
    });
    let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        label,
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        address_mode_u: wgpu::AddressMode::Repeat,
        address_mode_v: wgpu::AddressMode::Repeat,
        ..Default::default()
    });
    let level = |base_mip_level| {
        texture.create_view(&wgpu::TextureViewDescriptor {
            base_mip_level,
            mip_level_count: Some(1),
            ..Default::default()
        })
    };
    for to in 1..texture.mip_level_count() {
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label,
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&level(to - 1)),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
            ],
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &level(to),
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.draw(0..3, 0..1);
    }
}

/// Half as large, each texel the mean of the four it stands for.
const SHRINK: &str = "
@group(0) @binding(0) var larger: texture_2d<f32>;
@group(0) @binding(1) var repeating: sampler;
struct Corner {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
};
@vertex
fn vs(@builtin(vertex_index) i: u32) -> Corner {
    let uv = vec2<f32>(f32(i & 1u), f32(i >> 1u)) * 2.0;
    return Corner(vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0), uv);
}
@fragment
fn fs(in: Corner) -> @location(0) vec4<f32> {
    return textureSampleLevel(larger, repeating, in.uv, 0.0);
}
";

/// A texture a scene bakes into and its frames sample.
struct Bake {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    /// Each part's pipeline and rectangle.
    parts: Vec<(wgpu::RenderPipeline, [u32; 4])>,
    /// Binds a stand-in for the texture, which cannot be read while it is
    /// drawn into.
    group: wgpu::BindGroup,
    /// The part that repeats, its rectangle and its own texture.
    tile: Option<(usize, [u32; 4], wgpu::Texture)>,
    /// And the one the other parts read.
    source: Option<(usize, [u32; 4], wgpu::Texture)>,
    /// Where columns of a part are drawn before they are copied to it.
    beside: Option<(wgpu::Texture, wgpu::TextureView)>,
}

struct Frame {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
}

/// One full-screen shader and the frames it draws into.
pub struct Lens {
    label: &'static str,
    /// The GPU profiler's scopes: the bake, the layer, the frame,
    /// what is drawn ahead.
    scopes: [String; 4],
    /// One a variant, as `new` was given them.
    pipelines: Vec<wgpu::RenderPipeline>,
    uniforms: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    frames: Vec<Frame>,
    bake: Option<Bake>,
    layer: Option<Layer>,
    ahead: Option<Slices>,
    /// The overlay's pipelines.
    over: Vec<wgpu::RenderPipeline>,
    /// How deep what is drawn lies, for overlays to hide others
    /// ([`Overlay::hides`]): only while a frame is drawn, so it never leaves
    /// the GPU's tiles; and which overlays have one.
    depth: Option<wgpu::TextureView>,
    deep: Vec<bool>,
}

impl Lens {
    /// Compile `shader` (with `fs_main` as its fragment entry point) and make
    /// a uniform buffer of `uniform_size` bytes for it at binding 0: one
    /// pipeline for each of `variants`, its override constants. With `bake`,
    /// a texture its parts' entry points draw into ([`Lens::bake`]) and
    /// `fs_main` reads at bindings 1 and 2; without,
    /// they are bound to a texel that is never read. With `layer`, the
    /// layer's texture at binding 3, likewise; with `ahead`, its at 5. `overlays`
    /// are drawn over the frame.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        gpu: &Graphics,
        label: &'static str,
        shader: &str,
        uniform_size: u64,
        variants: &[&[(&str, f64)]],
        bake: Option<Baking>,
        layer: Option<Layering>,
        ahead: Option<Ahead>,
        overlays: &[Overlay],
    ) -> Self {
        let device = &gpu.device;
        // A test can try a shader without building it in.
        #[cfg(test)]
        let tried = std::env::var("LENS_SHADER_DIR").ok().and_then(|dir| {
            std::fs::read_to_string(Path::new(&dir).join(format!("{label}.wgsl"))).ok()
        });
        #[cfg(test)]
        let shader = tried.as_deref().unwrap_or(shader);
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some(label),
            source: wgpu::ShaderSource::Wgsl(shader.into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some(label),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 5,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 6,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 7,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some(label),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = |label: &str,
                        vs: &str,
                        fs: &str,
                        format: wgpu::TextureFormat,
                        blend: Option<wgpu::BlendState>,
                        hides: Option<bool>,
                        constants: &[(&str, f64)]| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some(vs),
                    buffers: &[],
                    compilation_options: wgpu::PipelineCompilationOptions {
                        constants,
                        ..Default::default()
                    },
                },
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(fs),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        // Every pixel drawn is painted, opaque, but the
                        // layer's shapes.
                        blend,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: wgpu::PipelineCompilationOptions {
                        constants,
                        ..Default::default()
                    },
                }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: hides.map(|hides| wgpu::DepthStencilState {
                    format: DEPTH,
                    depth_write_enabled: Some(hides),
                    // (The V3D's early test needs one direction all through.)
                    depth_compare: Some(wgpu::CompareFunction::LessEqual),
                    stencil: wgpu::StencilState::default(),
                    bias: wgpu::DepthBiasState::default(),
                }),
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: gpu.pipeline_cache(),
            })
        };
        let pipelines = variants
            .iter()
            .enumerate()
            .map(|(i, constants)| {
                let label = if variants.len() > 1 {
                    format!("{label} #{i}")
                } else {
                    label.to_string()
                };
                pipeline(
                    &label,
                    "vs_main",
                    "fs_main",
                    wgpu::TextureFormat::Rgba8Unorm,
                    None,
                    None,
                    constants,
                )
            })
            .collect();
        let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: uniform_size,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let texture = |label: &str, [width, height]: [u32; 2], format, usage| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d {
                        width,
                        height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage,
                    view_formats: &[],
                })
                .create_view(&wgpu::TextureViewDescriptor::default())
        };
        let stand_in = texture(
            label,
            [1, 1],
            BAKE_FORMAT,
            wgpu::TextureUsages::TEXTURE_BINDING,
        );
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some(label),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let repeating = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some(label),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let group = |view: &wgpu::TextureView,
                     layer: &wgpu::TextureView,
                     tile: &wgpu::TextureView,
                     ahead: &wgpu::TextureView,
                     soft: &wgpu::TextureView| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(label),
                layout: &layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: uniforms.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::Sampler(&sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::TextureView(layer),
                    },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: wgpu::BindingResource::TextureView(tile),
                    },
                    wgpu::BindGroupEntry {
                        binding: 5,
                        resource: wgpu::BindingResource::TextureView(ahead),
                    },
                    wgpu::BindGroupEntry {
                        binding: 6,
                        resource: wgpu::BindingResource::Sampler(&repeating),
                    },
                    wgpu::BindGroupEntry {
                        binding: 7,
                        resource: wgpu::BindingResource::TextureView(soft),
                    },
                ],
            })
        };
        let bake = bake.map(|baking| {
            // Copied to and from, for a part baked once and kept on disk.
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width: baking.size[0],
                    height: baking.size[1],
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: BAKE_FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::COPY_SRC
                    | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
            let parts = baking
                .parts
                .iter()
                .map(|&(entry, rect)| {
                    let name = if baking.parts.len() > 1 {
                        format!("{label} bake {entry}")
                    } else {
                        format!("{label} bake")
                    };
                    (
                        pipeline(&name, "vs_full", entry, BAKE_FORMAT, None, None, &[]),
                        rect,
                    )
                })
                .collect();
            let apart = |(part, rect): (usize, [u32; 4]), levels: u32| {
                let texture = device.create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d {
                        width: rect[2],
                        height: rect[3],
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: levels,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: BAKE_FORMAT,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING
                        | wgpu::TextureUsages::COPY_DST
                        | wgpu::TextureUsages::RENDER_ATTACHMENT,
                    view_formats: &[],
                });
                (part, rect, texture)
            };
            let tile = baking.tile.map(|tile| apart(tile, TILE_LEVELS));
            let source = baking.source.map(|source| apart(source, 1));
            let read = source.as_ref().map_or_else(
                || stand_in.clone(),
                |(_, _, t)| t.create_view(&wgpu::TextureViewDescriptor::default()),
            );
            let beside = baking.beside.map(|[width, height]| {
                let texture = device.create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d {
                        width,
                        height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: BAKE_FORMAT,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                    view_formats: &[],
                });
                let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
                (texture, view)
            });
            Bake {
                beside,
                parts,
                tile,
                source,
                group: group(&stand_in, &stand_in, &read, &stand_in, &stand_in),
                texture,
                view,
            }
        });
        let baked = bake.as_ref().map_or(&stand_in, |b| &b.view);
        let tile = bake.as_ref().and_then(|b| b.tile.as_ref()).map_or_else(
            || stand_in.clone(),
            |(_, _, t)| t.create_view(&wgpu::TextureViewDescriptor::default()),
        );
        let ahead = ahead.map(|ahead| {
            let make = |width: u32, usage| {
                device.create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d {
                        width,
                        height: ahead.size[1],
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: BAKE_FORMAT,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT | usage,
                    view_formats: &[],
                })
            };
            let texture = make(
                ahead.size[0],
                wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            );
            let slice = make(ahead.size[0] / ahead.slices, wgpu::TextureUsages::COPY_SRC);
            let pipelines = ahead
                .variants
                .iter()
                .enumerate()
                .map(|(i, constants)| {
                    pipeline(
                        &format!("{label} {} #{i}", ahead.entry),
                        "vs_full",
                        ahead.entry,
                        BAKE_FORMAT,
                        None,
                        None,
                        constants,
                    )
                })
                .collect();
            let below = ahead
                .below
                .iter()
                .map(|entry| {
                    let name = format!("{label} {entry}");
                    pipeline(&name, "vs_full", entry, BAKE_FORMAT, None, None, &[])
                })
                .collect();
            Slices {
                rows: ahead.rows,
                below,
                view: texture.create_view(&wgpu::TextureViewDescriptor::default()),
                slice_view: slice.create_view(&wgpu::TextureViewDescriptor::default()),
                texture,
                slice,
                pipelines,
                group: group(baked, &stand_in, &tile, &stand_in, &stand_in),
            }
        });
        let drawn_ahead = ahead.as_ref().map_or(&stand_in, |a| &a.view);
        let layer = layer.map(|layering| {
            let view = texture(
                label,
                [SIZE, SIZE],
                BAKE_FORMAT,
                wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            );
            let pipelines = layering
                .kinds
                .iter()
                .enumerate()
                .map(|(i, &(vertex, entry))| {
                    let soft = layering.soft.is_some_and(|(kinds, _)| kinds.contains(&i));
                    let constants: &[(&str, f64)] = if soft { &[("SOFT", 2.0)] } else { &[] };
                    pipeline(
                        &format!("{label} {entry}"),
                        vertex,
                        entry,
                        BAKE_FORMAT,
                        Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                        None,
                        constants,
                    )
                })
                .collect();
            let soft = layering.soft.map(|(kinds, laid)| {
                let view = texture(
                    label,
                    [SIZE / 2, SIZE / 2],
                    BAKE_FORMAT,
                    wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                );
                Soft {
                    kinds: kinds.to_vec(),
                    laid,
                    group: group(baked, &view, &tile, drawn_ahead, &stand_in),
                    view,
                }
            });
            let parts = layering.heights.iter().map(|&high| {
                let view = texture(
                    label,
                    [SIZE, high],
                    BAKE_FORMAT,
                    wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                );
                let soft = soft.as_ref().map_or(&stand_in, |s: &Soft| &s.view);
                let read_by = group(baked, &view, &tile, drawn_ahead, soft);
                (high, view, read_by)
            });
            Layer {
                parts: parts.collect(),
                soft,
                pipelines,
                group: group(baked, &stand_in, &tile, drawn_ahead, &stand_in),
                view,
                clear: std::cell::Cell::new(false),
            }
        });
        let over = overlays
            .iter()
            .enumerate()
            .map(|(i, overlay)| {
                pipeline(
                    &format!("{label} {} #{i}", overlay.entry),
                    overlay.vertex,
                    overlay.entry,
                    wgpu::TextureFormat::Rgba8Unorm,
                    overlay.blend.then_some(wgpu::BlendState {
                        color: wgpu::BlendState::ALPHA_BLENDING.color,
                        // The frame stays opaque.
                        alpha: wgpu::BlendComponent {
                            src_factor: wgpu::BlendFactor::Zero,
                            dst_factor: wgpu::BlendFactor::One,
                            operation: wgpu::BlendOperation::Add,
                        },
                    }),
                    overlay.hides,
                    overlay.constants,
                )
            })
            .collect();
        let bind_group = group(
            baked,
            layer.as_ref().map_or(&stand_in, |l| &l.view),
            &tile,
            drawn_ahead,
            layer
                .as_ref()
                .and_then(|l| l.soft.as_ref())
                .map_or(&stand_in, |soft| &soft.view),
        );
        let deep: Vec<bool> = overlays.iter().map(|o| o.hides.is_some()).collect();
        let depth = deep.contains(&true).then(|| {
            let usage = wgpu::TextureUsages::RENDER_ATTACHMENT;
            texture(label, [SIZE, SIZE], DEPTH, usage)
        });
        let frames = (0..SLOTS)
            .map(|_| {
                let texture = device.create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d {
                        width: SIZE,
                        height: SIZE,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    // Slint samples it; COPY_SRC is only used by the previews.
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                        | wgpu::TextureUsages::TEXTURE_BINDING
                        | wgpu::TextureUsages::COPY_SRC,
                    view_formats: &[],
                });
                let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
                Frame { texture, view }
            })
            .collect();
        Self {
            label,
            scopes: ["bake", "layer", "frame", "ahead"].map(|part| format!("{label} {part}")),
            pipelines,
            uniforms,
            bind_group,
            frames,
            bake,
            layer,
            ahead,
            over,
            depth,
            deep,
        }
    }

    /// Write `uniforms` and draw the bake's part `part` with them into its
    /// rectangle of the bake texture, keeping the rest, without waiting for
    /// the GPU. Frames drawn after it read it.
    pub fn bake(&self, gpu: &Graphics, uniforms: &[u8], part: usize) {
        self.bake_slices(gpu, uniforms, part, 0..1, 1);
    }

    /// As [`Lens::bake`], but only the columns `slices` of the part's
    /// rectangle cut in `of`: for a part too dear to draw in one frame.
    pub fn bake_slices(
        &self,
        gpu: &Graphics,
        uniforms: &[u8],
        part: usize,
        slices: std::ops::Range<u32>,
        of: u32,
    ) {
        let Some(bake) = &self.bake else {
            return;
        };
        let (pipeline, [x, y, width, height]) = &bake.parts[part];
        let from = width * slices.start / of;
        let to = width * slices.end / of;
        gpu.queue.write_buffer(&self.uniforms, 0, uniforms);
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some(self.label),
            });
        gpu.profiled(&self.scopes[0], &mut encoder, |encoder| {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some(self.label),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &bake.view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_scissor_rect(x + from, *y, to - from, *height);
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &bake.group, &[]);
            pass.draw(0..3, 0..1);
        });
        let apart = [&bake.tile, &bake.source].into_iter().flatten();
        for (_, [x, y, width, height], tile) in apart.filter(|(of, ..)| *of == part) {
            let mut from = bake.texture.as_image_copy();
            from.origin = wgpu::Origin3d { x: *x, y: *y, z: 0 };
            let size = wgpu::Extent3d {
                width: *width,
                height: *height,
                depth_or_array_layers: 1,
            };
            encoder.copy_texture_to_texture(from, tile.as_image_copy(), size);
            if tile.mip_level_count() > 1 {
                shrink(gpu, &mut encoder, tile);
            }
        }
        gpu.submit(encoder.finish());
    }

    /// Draw `columns` of the bake's part `part`, from its column `from` on, while
    /// frames show the rest: beside the texture and then copied to it, for
    /// drawn there the GPU would load and store all of it. The part's shader is
    /// told `from` by `uniforms`; what it draws starts at the corner.
    pub fn bake_beside(
        &self,
        gpu: &Graphics,
        uniforms: &[u8],
        part: usize,
        from: u32,
        columns: u32,
    ) {
        let Some(bake) = &self.bake else {
            return;
        };
        let Some((texture, view)) = &bake.beside else {
            return;
        };
        let (pipeline, [x, y, _, height]) = &bake.parts[part];
        gpu.queue.write_buffer(&self.uniforms, 0, uniforms);
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some(self.label),
            });
        gpu.profiled(&self.scopes[0], &mut encoder, |encoder| {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some(self.label),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_scissor_rect(0, 0, columns, *height);
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &bake.group, &[]);
            pass.draw(0..3, 0..1);
        });
        let mut to = bake.texture.as_image_copy();
        to.origin = wgpu::Origin3d {
            x: x + from,
            y: *y,
            z: 0,
        };
        let size = wgpu::Extent3d {
            width: columns,
            height: *height,
            depth_or_array_layers: 1,
        };
        encoder.copy_texture_to_texture(texture.as_image_copy(), to, size);
        gpu.submit(encoder.finish());
    }

    /// Bake part `part` for good: read from `file` if it holds it, else
    /// drawn, waited for and kept there, for a part too dear to draw at
    /// every start. Without a file it is only drawn.
    pub fn bake_kept(&self, gpu: &Graphics, uniforms: &[u8], part: usize, file: Option<&Path>) {
        let Some(bake) = &self.bake else {
            return;
        };
        let [x, y, width, height] = bake.parts[part].1;
        // Half floats, four to a texel.
        let row = width * 8;
        let at = wgpu::TexelCopyTextureInfo {
            texture: &bake.texture,
            mip_level: 0,
            origin: wgpu::Origin3d { x, y, z: 0 },
            aspect: wgpu::TextureAspect::All,
        };
        let size = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let kept = file
            .and_then(|f| std::fs::read(f).ok())
            // A blank one was read back before it was drawn, as an earlier
            // version could: draw it again.
            .filter(|bytes| {
                bytes.len() == (row * height) as usize && bytes.iter().any(|&b| b != 0)
            });
        if let Some(bytes) = kept {
            let layout = wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row),
                rows_per_image: Some(height),
            };
            gpu.write_texture(&bake.texture, 0, at.origin, bytes, layout, size);
            return;
        }
        self.bake(gpu, uniforms, part);
        let Some(file) = file else {
            return;
        };
        let padded =
            row.div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(self.label),
            size: u64::from(padded * height),
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some(self.label),
            });
        encoder.copy_texture_to_buffer(
            at,
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded),
                    rows_per_image: Some(height),
                },
            },
            size,
        );
        // After the bake, which the UI thread may not have submitted yet, and
        // mapped only once it is done: a mapped buffer cannot be submitted.
        gpu.submit(encoder.finish());
        if gpu.wait(READ_BACK).is_none() {
            tracing::warn!("a bake took too long to read back; not kept");
            return;
        }
        let slice = buffer.slice(..);
        let (tell, told) = mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |mapped| {
            tell.send(mapped.is_ok()).ok();
        });
        let until = Instant::now() + READ_BACK;
        loop {
            let _ = gpu.device.poll(wgpu::PollType::Poll);
            match told.recv_timeout(Duration::from_millis(1)) {
                Ok(true) => break,
                Err(mpsc::RecvTimeoutError::Timeout) if Instant::now() < until => {}
                _ => return,
            }
        }
        let Ok(data) = slice.get_mapped_range() else {
            return;
        };
        let mut bytes = Vec::with_capacity((row * height) as usize);
        for r in 0..height as usize {
            let start = r * padded as usize;
            bytes.extend_from_slice(&data[start..start + row as usize]);
        }
        drop(data);
        buffer.unmap();
        let saved = file
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(file, bytes));
        if let Err(error) = saved {
            tracing::warn!(%error, file = %file.display(), "could not keep a bake");
        }
    }

    /// Write `uniforms` and draw `shot` into `frame`, without waiting for the
    /// GPU: first what is drawn ahead, then the layer, cleared, each of its
    /// shapes its kind's quads for that range of instances.
    pub fn render_shot(
        &self,
        gpu: &Graphics,
        uniforms: &[u8],
        frame: usize,
        shot: Shot,
    ) -> Result<()> {
        let Shot {
            variant,
            shapes,
            over,
            ahead,
            band,
        } = shot;
        let part = band.and_then(|[from, high]| {
            let layer = self.layer.as_ref().filter(|_| !shapes.is_empty())?;
            let (_, view, read_by) = layer.parts.iter().find(|(h, ..)| *h == high)?;
            Some((from, view, read_by))
        });
        gpu.queue.write_buffer(&self.uniforms, 0, uniforms);
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some(self.label),
            });
        if let (Some(drawing), Some(a)) = (ahead, &self.ahead) {
            let slice = drawing.slice;
            gpu.profiled(&self.scopes[3], &mut encoder, |encoder| {
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some(self.label),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: if slice.is_some() {
                            &a.slice_view
                        } else {
                            &a.view
                        },
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                let width = match slice {
                    Some(_) => a.slice.width(),
                    None => a.texture.width(),
                };
                let above = a.texture.height() - a.rows;
                pass.set_bind_group(0, &a.group, &[]);
                pass.set_scissor_rect(0, 0, width, above);
                pass.set_pipeline(&a.pipelines[drawing.variant]);
                pass.draw(0..3, 0..1);
                if let Some(below) = drawing.below {
                    let (part, of) = drawing.part;
                    let high = a.rows / of;
                    pass.set_scissor_rect(0, above + part * high, width, high);
                    pass.set_pipeline(&a.below[below]);
                    pass.draw(0..3, 0..1);
                }
            });
            if let Some(slice) = slice {
                let mut to = a.texture.as_image_copy();
                to.origin.x = slice * a.slice.width();
                let mut from = a.slice.as_image_copy();
                let above = a.texture.height() - a.rows;
                let (part, of) = drawing.part;
                let high = a.rows / of;
                // What lies above those rows, and the part of them drawn.
                for (row, rows) in [(0, above), (above + part * high, high)] {
                    (from.origin.y, to.origin.y) = (row, row);
                    let size = wgpu::Extent3d {
                        height: rows,
                        ..a.slice.size()
                    };
                    encoder.copy_texture_to_texture(from, to, size);
                }
            }
        }
        if let Some(layer) = self
            .layer
            .as_ref()
            .filter(|l| !(shapes.is_empty() && l.clear.get()))
        {
            if part.is_none() {
                layer.clear.set(shapes.is_empty());
            }
            let is_soft = |kind: usize| {
                let soft = layer.soft.as_ref();
                soft.is_some_and(|soft| soft.kinds.contains(&kind))
            };
            let draw = |encoder: &mut wgpu::CommandEncoder, view: &wgpu::TextureView, soft| {
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some(self.label),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                if let Some((from, ..)) = part.filter(|_| !soft) {
                    let size = SIZE as f32;
                    pass.set_viewport(0.0, -(from as f32), size, size, 0.0, 1.0);
                }
                for (kind, instances) in shapes {
                    if is_soft(*kind) != soft {
                        continue;
                    }
                    let laid = layer.soft.as_ref().filter(|soft| soft.laid == *kind);
                    pass.set_bind_group(0, laid.map_or(&layer.group, |soft| &soft.group), &[]);
                    pass.set_pipeline(&layer.pipelines[*kind]);
                    pass.draw(0..6, instances.clone());
                }
            };
            gpu.profiled(&self.scopes[1], &mut encoder, |encoder| {
                if let Some(soft) = &layer.soft
                    && shapes.iter().any(|(kind, _)| is_soft(*kind))
                {
                    draw(encoder, &soft.view, true);
                }
                draw(
                    encoder,
                    part.map_or(&layer.view, |(_, view, _)| view),
                    false,
                );
            });
        }
        let deep = over.iter().any(|(at, _)| self.deep[*at]);
        let depth = self.depth.as_ref().filter(|_| deep);
        gpu.profiled(&self.scopes[2], &mut encoder, |encoder| {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some(self.label),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.frames[frame].view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        // The corners outside the polygon, which is
                        // painted over in full.
                        load: wgpu::LoadOp::Clear(outside()),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: depth.map(|view| {
                    wgpu::RenderPassDepthStencilAttachment {
                        view,
                        depth_ops: Some(wgpu::Operations {
                            load: wgpu::LoadOp::Clear(1.0),
                            store: wgpu::StoreOp::Discard,
                        }),
                        stencil_ops: None,
                    }
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            let group = part.map_or(&self.bind_group, |(.., read_by)| read_by);
            pass.set_bind_group(0, group, &[]);
            if let Some(variant) = variant {
                pass.set_pipeline(&self.pipelines[variant]);
                pass.draw(0..SIDES * 3, 0..1);
            }
            for (at, quads) in over {
                pass.set_pipeline(&self.over[*at]);
                pass.draw(0..6, 0..*quads);
            }
        });
        gpu.submit(encoder.finish());
        Ok(())
    }

    /// The frame as a wgpu texture, which is what crosses to the UI thread.
    pub fn texture(&self, frame: usize) -> wgpu::Texture {
        self.frames[frame].texture.clone()
    }

    /// One frame read back as RGBA pixels, for the previews and tests.
    #[cfg(test)]
    pub fn read_back(&self, gpu: &Graphics, frame: usize) -> Vec<u8> {
        read_texture(gpu, &self.frames[frame].texture)
    }
}

/// A frame's texture as RGBA pixels.
#[cfg(test)]
fn read_texture(gpu: &Graphics, texture: &wgpu::Texture) -> Vec<u8> {
    let padded_row = (SIZE * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
        * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Lens readback"),
        size: (padded_row as u64) * (SIZE as u64),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = gpu
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("Lens readback"),
        });
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded_row),
                rows_per_image: Some(SIZE),
            },
        },
        wgpu::Extent3d {
            width: SIZE,
            height: SIZE,
            depth_or_array_layers: 1,
        },
    );
    gpu.queue.submit(std::iter::once(encoder.finish()));
    let slice = buffer.slice(..);
    slice.map_async(wgpu::MapMode::Read, |_| {});
    gpu.device.poll(wgpu::PollType::wait_indefinitely()).ok();
    let mut pixels = Vec::with_capacity((SIZE * SIZE * 4) as usize);
    {
        let data = slice.get_mapped_range().expect("a mapped frame");
        for row in 0..SIZE as usize {
            let start = row * padded_row as usize;
            pixels.extend_from_slice(&data[start..start + (SIZE * 4) as usize]);
        }
    }
    buffer.unmap();
    pixels
}

/// A small deterministic generator for the scenes' layouts, so the same seed
/// always gives the same sky and the same slide.
#[derive(Clone)]
pub struct Dice(u64);

impl Dice {
    pub fn new(seed: u64) -> Self {
        Self(seed ^ 0x9e37_79b9_7f4a_7c15)
    }

    /// The next value in 0..1.
    pub fn next(&mut self) -> f32 {
        // SplitMix64.
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^= z >> 31;
        (z >> 40) as f32 / (1u64 << 24) as f32
    }

    /// A value between `lo` and `hi`.
    pub fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.next()
    }

    /// 1 or -1, evenly.
    pub fn sign(&mut self) -> f32 {
        if self.next() < 0.5 { 1.0 } else { -1.0 }
    }

    /// `0..n` in an order shuffled by the dice.
    pub fn order(&mut self, n: usize) -> Vec<usize> {
        let mut order: Vec<usize> = (0..n).collect();
        for i in (1..n).rev() {
            let j = ((self.next() * (i + 1) as f32) as usize).min(i);
            order.swap(i, j);
        }
        order
    }
}

/// Where a tour that holds each stop `hold` seconds after a move of
/// `move_time` seconds to it is, `since` seconds after it set out from stop
/// `offset` (the first, moved on or back by swipes): the stop, and how far
/// into the move to it, from 0 (setting out) to 1 (settled). A swipe starts a
/// fresh move to its stop, so `since` counts from the last one.
pub fn tour_at(since: f64, offset: i64, hold: f64, move_time: f64) -> (i64, f32) {
    let leg = hold + move_time;
    let elapsed = since.max(0.0);
    let legs = (elapsed / leg).floor();
    let into = elapsed - legs * leg;
    let stop = offset + legs as i64;
    let arrived = (into / move_time).min(1.0) as f32;
    (stop, arrived)
}

/// `a` round into `0..n`.
pub fn wrap(a: i64, n: usize) -> usize {
    a.rem_euclid(n as i64) as usize
}

/// The smoothstep curve from 0 at `a` to 1 at `b`.
pub fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_dice_repeat_for_a_seed() {
        let a: Vec<f32> = (0..8).scan(Dice::new(7), |d, _| Some(d.next())).collect();
        let b: Vec<f32> = (0..8).scan(Dice::new(7), |d, _| Some(d.next())).collect();
        assert_eq!(a, b);
        assert!(a.iter().all(|v| (0.0..1.0).contains(v)));
        let mut order = Dice::new(3).order(11);
        order.sort();
        assert_eq!(order, (0..11).collect::<Vec<_>>());
    }

    #[test]
    fn a_tour_moves_on_after_each_hold() {
        assert_eq!(tour_at(0.0, 0, 60.0, 5.0), (0, 0.0));
        assert_eq!(tour_at(30.0, 0, 60.0, 5.0), (0, 1.0));
        let (stop, arrived) = tour_at(67.5, 0, 60.0, 5.0);
        assert_eq!(stop, 1);
        assert!((arrived - 0.5).abs() < 1e-6);
        assert_eq!(tour_at(0.0, -2, 60.0, 5.0).0, -2);
        assert_eq!(wrap(-2, 11), 9);
    }

    /// Time the diagnostic steps of `LENS_SCENE` whose label holds one of
    /// `LENS_STEPS` (split at `|`), and draw each to `LENS_PREVIEW_DIR` if
    /// set. With `LENS_SHADER_DIR`, a folder with the whole shader as
    /// `Porthole.wgsl`, say, it tries a change without a build.
    #[test]
    #[ignore = "a benchmark; needs a working GPU adapter"]
    fn try_steps() {
        use crate::visuals::Visual;
        let gpu = crate::gpu::headless().expect("a GPU adapter");
        let name = std::env::var("LENS_SCENE").unwrap_or_default();
        let mut scene: Box<dyn Visual> = match &*name {
            "observatory" => Box::new(crate::observatory::Observatory::new(&gpu).expect(&name)),
            "microscope" => Box::new(crate::microscope::Microscope::new(&gpu).expect(&name)),
            "nautilus" => Box::new(crate::dive3d::Nautilus::skipping(&gpu).expect(&name)),
            _ => Box::new(crate::porthole::Porthole::new(&gpu).expect(&name)),
        };
        let wanted = std::env::var("LENS_STEPS").unwrap_or_default();
        let wanted: Vec<&str> = wanted.split('|').collect();
        let dir = std::env::var_os("LENS_PREVIEW_DIR");
        // The benchmark's seed, so its steps.
        let seed = crate::diagnostics::SEED;
        scene.render(&gpu, 0.0, seed, 0).expect("a frame");
        let mut step = 0;
        while let Some((what, clock)) = scene.diagnose(step) {
            step += 1;
            if !wanted.iter().any(|w| what.contains(w)) {
                continue;
            }
            // `LENS_AFTER` seconds on, to see how a sight goes on.
            let after = std::env::var("LENS_AFTER").ok();
            let after = after.map_or(0.0, |s| s.parse().expect("seconds"));
            let clock = clock.unwrap_or(0.0) + after;
            let draw = |scene: &mut dyn Visual, i: usize| {
                let at = clock + i as f64 / 60.0;
                scene.render(&gpu, at, seed, i % SLOTS).expect("a frame");
                gpu.device.poll(wgpu::PollType::wait_indefinitely()).ok();
            };
            // The first bakes, and brings the GPU's clock up.
            (0..12).for_each(|i| draw(&mut *scene, i));
            // How long the frames take, and the slowest of them and which.
            let time = |scene: &mut dyn Visual, frames: std::ops::Range<usize>| {
                let (mut sum, mut slowest) = (0.0, (0.0f64, 0));
                for i in frames {
                    let begun = Instant::now();
                    draw(scene, i);
                    let ms = begun.elapsed().as_secs_f64() * 1e3;
                    sum += ms;
                    if ms > slowest.0 {
                        slowest = (ms, i);
                    }
                }
                (sum, slowest)
            };
            let (sum, first) = time(&mut *scene, 12..36);
            println!("{:6.2} ms  {what}", sum / 24.0);
            let pixels = dir
                .is_some()
                .then(|| read_texture(&gpu, &scene.texture(35 % SLOTS)));
            // A change of stop comes at the 30th, and its sky is drawn over
            // the next few.
            let (_, then) = time(&mut *scene, 36..72);
            let (ms, frame) = if then.0 > first.0 { then } else { first };
            println!("        slowest {ms:.2} ms, frame {frame}");
            if let (Some(dir), Some(pixels)) = (&dir, pixels) {
                let file: String = what
                    .chars()
                    .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
                    .collect();
                let path = Path::new(dir).join(format!("{file}.png"));
                let kind = image::ExtendedColorType::Rgba8;
                image::save_buffer(&path, &pixels, SIZE, SIZE, kind).expect("a picture");
            }
        }
    }

    /// Time both eyepiece scenes on whatever adapter is present, over a few
    /// targets and slides each. Only useful against another run on the same
    /// machine.
    #[test]
    #[ignore = "a benchmark; needs a working GPU adapter"]
    fn frame_time() {
        use crate::visuals::Visual;
        let gpu = crate::gpu::headless().expect("a GPU adapter");
        let scenes: [(&str, Box<dyn Visual>); 3] = [
            (
                "observatory",
                Box::new(crate::observatory::Observatory::new(&gpu).expect("an observatory")),
            ),
            (
                "microscope",
                Box::new(crate::microscope::Microscope::new(&gpu).expect("a microscope")),
            ),
            (
                "porthole",
                Box::new(crate::porthole::Porthole::new(&gpu).expect("a porthole")),
            ),
        ];
        for (name, mut scene) in scenes {
            let frames = 240;
            let mut worst = 0.0f64;
            let started = std::time::Instant::now();
            for i in 0..frames {
                let begun = std::time::Instant::now();
                // A frame every two seconds: through several stops.
                scene
                    .render(&gpu, i as f64 * 2.0, 1, i % SLOTS)
                    .expect("a frame");
                gpu.device.poll(wgpu::PollType::wait_indefinitely()).ok();
                worst = worst.max(begun.elapsed().as_secs_f64());
            }
            let mean = started.elapsed().as_secs_f64() / frames as f64;
            println!(
                "{name} frame: mean {:.3} ms, worst {:.3} ms",
                mean * 1e3,
                worst * 1e3
            );
            // Then every stop the scene's diagnostic run steps through,
            // settled: what each target or slide costs by itself.
            let mut step = 0;
            while let Some((what, clock)) = scene.diagnose(step) {
                let clock = clock.unwrap_or(0.0);
                let begun = std::time::Instant::now();
                for i in 0..8 {
                    scene
                        .render(&gpu, clock + i as f64 * 0.25, 1, i % SLOTS)
                        .expect("a frame");
                    gpu.device.poll(wgpu::PollType::wait_indefinitely()).ok();
                }
                println!(
                    "  {name} {what}: {:.3} ms",
                    begun.elapsed().as_secs_f64() * 1e3 / 8.0
                );
                step += 1;
            }
            scene.end_diagnosis();
        }
    }
}
