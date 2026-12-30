//! The Nautilus' voyage as a real 3D scene.
//!
//! Seventeen biomes in the order each visit's seed shuffles them, with the swipes
//! and the dive profile of [`crate::voyage`], rasterised: a seabed built in
//! tiles as it comes into view ([`terrain`]), procedurally generated models placed and
//! animated each frame by [`world`], a depth buffer and one sample. A
//! pixel only pays for what actually covers it, instead of every pixel asking
//! every feature whether it is there.
//!
//! The window itself is not part of the 3D scene: the 1080 sea texture is
//! handed straight to Slint as the full panel.

#[cfg(test)]
mod feature_costs;
mod heightmap;
mod helm;
mod mesh;
mod par;
#[cfg(test)]
mod places;
mod stream;
mod terrain;
mod textures;
pub(crate) mod world;

/// The museum's paintings, built from `assets/museum` by `build.rs`: their
/// canvases' sizes and an ETC2 texture array of them, one layer each.
pub mod paintings {
    /// A painting as the museum hangs it: which hall, its canvas in
    /// centimetres, and for its label, what it is and who painted it.
    #[allow(dead_code)]
    pub struct Painting {
        pub masters: bool,
        pub height: f32,
        pub width: f32,
        /// The source image's size, before it is fitted to a layer.
        pub pixels: [u32; 2],
        pub title: &'static str,
        pub painter: &'static str,
    }

    include!(concat!(env!("OUT_DIR"), "/museum.rs"));
}

use anyhow::Result;
use slint::wgpu_30::wgpu;

use crate::gpu::Graphics;
use crate::visuals::Visual;
use crate::voyage::{Biome, Voyage, seed_of};
use helm::{Helm, Pose};
use mesh::{Library, Lod, Vertex};
use terrain::Terrain;
use world::{Frame, Instance, Seabed, Sprite, StaticCache, World};

/// Edge of the panel-sized sea.
pub const SIZE: u32 = 1080;

/// The ice bake: a 64-unit square around the camera, 512 texels across, at
/// the highest ice frequency's Nyquist and a bit over.
const ICE_BAKE_SIZE: f32 = 64.0;
const ICE_BAKE_RES: u32 = 512;
const ICE_BAKE_HALF: f32 = ICE_BAKE_SIZE * 0.5;

/// The benchmark's moments of the salon, on the visit's own circuit: the
/// first leg seen from the bow and from the stern, and the first crossing
/// between windows, as the shutters close (the salon drawn and the sea
/// round it at the eye's wide view, the dearest frame of a crossing) and
/// with them all shut. Then every other moment of the circuit with the
/// shutters partly shut, closing and opening: the slowest frames of the
/// voyage, by how much depending on the seas either side.
fn salon_steps(seed: f32, order: &[usize]) -> Vec<(String, f64)> {
    use crate::voyage::{LEG, leg_seconds};
    use helm::windows::{Window, crossing, first_change, window};
    let legs = order.len() as i64;
    let title = |leg: i64| sea_title(order[leg.rem_euclid(legs) as usize]);
    let mut steps = Vec::new();
    for (name, w) in [("bow", Window::Bow), ("stern", Window::Stern)] {
        if let Some(leg) = (0..legs).find(|&l| window(seed, l) == w) {
            steps.push((
                format!("{name} window · {}", title(leg)),
                leg_seconds(leg as usize, 0.5),
            ));
        }
    }
    let at = |b: i64, s: f64| leg_seconds(0, crossing(b, s) / LEG);
    let way = |b: i64| format!("{:?} to {:?}", window(seed, b - 1), window(seed, b)).to_lowercase();
    let first = first_change(seed, legs);
    if let Some(b) = first {
        steps.push((format!("salon, shutters closing · {}", way(b)), at(b, 0.30)));
        steps.push((format!("salon, shuttered · {}", way(b)), at(b, 0.50)));
    }
    for b in (1..legs).filter(|&b| window(seed, b - 1) != window(seed, b)) {
        for (what, s) in [("closing", 0.30), ("opening", 0.70)] {
            // The first crossing's closing is timed above.
            if what == "closing" && first == Some(b) {
                continue;
            }
            steps.push((
                format!("salon, shutters {what} into {} · {}", title(b), way(b)),
                at(b, s),
            ));
        }
    }
    steps
}

/// The size the sea is rendered at before Slint scales it to the panel. The
/// low-spec references all expose this (URP's Render Scale, Godot's
/// `scaling_3d/scale`); one draws it whole by default and a benchmark can ask
/// for less with `SPOTIFY_ROUND_RENDER_SCALE`.
fn render_size() -> u32 {
    let scale = std::env::var("SPOTIFY_ROUND_RENDER_SCALE")
        .or_else(|_| std::env::var("DIVE3D_RENDER_SCALE"))
        .ok()
        .and_then(|v| v.trim().parse::<f32>().ok())
        .unwrap_or(1.0)
        .clamp(0.5, 1.0);
    ((SIZE as f32 * scale).round() as u32).max(2)
}
/// Samples per pixel. Multisampling quarters the pixels each of the Pi GPU's
/// tiles holds, and the tiles' fixed costs outweighed the smoother edges, which
/// the upscale softens anyway; the one sample keeps the fading models smooth by
/// blending their coverage over the water (see the fading pipeline).
const SAMPLES: u32 = 1;
const MULTISAMPLED: bool = SAMPLES > 1;
/// A coarser level of detail is drawn only where its surface strays from the
/// full model's by less than `LOD_ERROR`, in pixels of the sea, which is
/// drawn at the panel's `SIZE` and no finer, so no difference smaller can be drawn; and, unless
/// its colours and normals stray by less than `LOD_STRAY` too, where the
/// triangles it changed are under `LOD_EDGE` pixels, so whatever shading it
/// dropped was finer than a couple of pixels.
///
/// Tightened from 2 and 6 pixels when the seas got their sight
/// (`world::SIGHT`): what the cull beyond it saved buys the nearer models
/// their finer levels further out (`DIVE3D_LOD=2,6` prices it).
const LOD_ERROR: f32 = 1.5;
const LOD_STRAY: f32 = 0.1;
const LOD_EDGE: f32 = 4.5;
/// The corner mask's triangles: six vertices to each of `MASK_SEGMENTS` in
/// `scene.wesl`.
const MASK_VERTICES: u32 = 6 * 64;
const NEAR: f32 = 0.05;
const MAX_INSTANCES: usize = 24_576;
const MAX_SPRITES: usize = 8_192;
/// How many quads a vent plume's ribbon is drawn in (`vs_plume`).
const PLUME_SEGMENTS: u32 = 4;
const MAX_TUNNEL_VERTICES: usize = 16_384;
const MAX_TUNNEL_INDICES: usize = 98_304;
/// The scene's shader, linked from `shaders/scene.wesl` by `build.rs`.
pub(crate) const SCENE_SHADER: &str = include_str!(concat!(env!("OUT_DIR"), "/scene.wgsl"));

/// [`SCENE_SHADER`], or in a test the file `DIVE3D_SHADER` names, so a change
/// to it can be timed on the Pi without a build.
fn scene_shader() -> std::borrow::Cow<'static, str> {
    #[cfg(test)]
    if let Ok(path) = std::env::var("DIVE3D_SHADER") {
        return std::fs::read_to_string(path)
            .expect("the shader to try")
            .into();
    }
    SCENE_SHADER.into()
}
const COLOUR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

/// The caustic tile, generated once on the CPU: two sines and a pow in Rust
/// instead of in every vertex shader. The CPU side of the caustic precompute,
/// split out so it can be timed without a GPU. One byte a texel: the lighting
/// samples it at every vertex, so it stays as small as it can be.
fn caustic_texels() -> Vec<u8> {
    ripple_texels()
        .as_chunks::<4>()
        .0
        .iter()
        .map(|t| t[0])
        .collect()
}

/// The water surface's tile, for the surface seen from below
/// (`water_ceiling`): red is the caustic web again, green and blue the
/// slopes of a tile of ripples along its x and y, alpha their height. Every
/// term is periodic over the tile, so it repeats without a seam.
fn ripple_texels() -> Vec<u8> {
    const SIZE: usize = CAUSTIC_SIZE as usize;
    // The ripples: wave vectors of whole turns over the tile, in every
    // direction but more across the wind (x) than along it, the shorter the
    // lower but nearly as steep, as a sea's chop is; each slope scaled so the tile's steepest
    // stays within the byte.
    let waves: Vec<([f32; 2], f32, f32)> = (0..28u32)
        .map(|n| {
            let r = |salt: u32| {
                let h = (n.wrapping_mul(2_654_435_761) ^ salt.wrapping_mul(40_503))
                    .wrapping_mul(2_246_822_519);
                (h >> 8) as f32 / (1u32 << 24) as f32
            };
            let length = 4.0 + 28.0 * r(1).powf(1.3);
            let angle = (r(2) - 0.5) * 2.4
                + if n % 3 == 0 {
                    std::f32::consts::FRAC_PI_2
                } else {
                    0.0
                };
            let k = [
                (angle.cos() * length).round(),
                (angle.sin() * length).round(),
            ];
            let k = if k == [0.0, 0.0] { [3.0, 1.0] } else { k };
            (k, length.powf(-1.15), r(3) * std::f32::consts::TAU)
        })
        .collect();
    let steepest: f32 = waves
        .iter()
        .map(|(k, a, _)| a * k[0].hypot(k[1]))
        .sum::<f32>()
        * 0.55;
    let tallest: f32 = waves.iter().map(|w| w.1).sum::<f32>();
    let mut texels = vec![0u8; SIZE * SIZE * 4];
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    for y in 0..SIZE {
        for x in 0..SIZE {
            let p = [x as f32 / SIZE as f32, y as f32 / SIZE as f32];
            let (u, v) = (p[0] * std::f32::consts::TAU, p[1] * std::f32::consts::TAU);
            let a = (u * 2.0 + (v * 3.0).sin()).sin();
            let b = (v * 2.0 + (u * 5.0).sin() + 1.7).sin();
            let c = (a + b).abs().mul_add(-0.5, 1.0).max(0.0).powf(7.0);
            let (mut sx, mut sy, mut h) = (0.0f32, 0.0f32, 0.0f32);
            for &(k, amp, phase) in &waves {
                let at = (k[0] * p[0] + k[1] * p[1]) * std::f32::consts::TAU + phase;
                h += amp * at.sin();
                sx += amp * k[0] * at.cos();
                sy += amp * k[1] * at.cos();
            }
            let o = (y * SIZE + x) * 4;
            texels[o] = (c * 255.0) as u8;
            texels[o + 1] = byte(0.5 + 0.5 * sx / steepest);
            texels[o + 2] = byte(0.5 + 0.5 * sy / steepest);
            texels[o + 3] = byte(0.5 + 0.5 * h / tallest);
        }
    }
    texels
}

/// The caustic tile's side, in texels.
const CAUSTIC_SIZE: u32 = 256;

/// The ripple tile's mip chain, each level the mean of four of the one
/// before: far off, the ripples' slopes average out instead of shimmering.
fn ripple_levels() -> Vec<Vec<u8>> {
    let mut levels = vec![ripple_texels()];
    let mut side = CAUSTIC_SIZE as usize;
    while side > 1 {
        let half = side / 2;
        let last = levels.last().expect("the full level");
        let mut next = vec![0u8; half * half * 4];
        for y in 0..half {
            for x in 0..half {
                for c in 0..4 {
                    let at = |dx: usize, dy: usize| {
                        u32::from(last[((2 * y + dy) * side + 2 * x + dx) * 4 + c])
                    };
                    next[(y * half + x) * 4 + c] =
                        ((at(0, 0) + at(1, 0) + at(0, 1) + at(1, 1) + 2) / 4) as u8;
                }
            }
        }
        levels.push(next);
        side = half;
    }
    levels
}

/// A texture array of `side` texels a side from painted layers and their
/// mip chains (`levels[mip][layer]`, RGBA8, or RG8 for two channels a
/// texel). An empty layer is left as the GPU clears it.
fn surface_array(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    label: &str,
    side: usize,
    painted: &[Vec<Vec<u8>>],
) -> wgpu::Texture {
    let layers = painted[0].len() as u32;
    // Four channels a texel, or two for a normal map's.
    let texel = painted[0]
        .iter()
        .find(|layer| !layer.is_empty())
        .map_or(4, |layer| layer.len() / (side * side));
    let format = match texel {
        2 => wgpu::TextureFormat::Rg8Unorm,
        _ => wgpu::TextureFormat::Rgba8Unorm,
    };
    let surfaces = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: side as u32,
            height: side as u32,
            depth_or_array_layers: layers,
        },
        mip_level_count: painted.len() as u32,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    for (level, mip) in painted.iter().enumerate() {
        let size = (side >> level).max(1) as u32;
        for (layer, texels) in mip.iter().enumerate() {
            if texels.is_empty() {
                continue;
            }
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &surfaces,
                    mip_level: level as u32,
                    origin: wgpu::Origin3d {
                        x: 0,
                        y: 0,
                        z: layer as u32,
                    },
                    aspect: wgpu::TextureAspect::All,
                },
                texels,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(size * texel as u32),
                    rows_per_image: Some(size),
                },
                wgpu::Extent3d {
                    width: size,
                    height: size,
                    depth_or_array_layers: 1,
                },
            );
        }
    }
    surfaces
}

fn caustic_texture(device: &wgpu::Device, queue: &wgpu::Queue) -> wgpu::Texture {
    let texels = caustic_texels();
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Dive3d caustics"),
        size: wgpu::Extent3d {
            width: CAUSTIC_SIZE,
            height: CAUSTIC_SIZE,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::R8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        &texels,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(CAUSTIC_SIZE),
            rows_per_image: Some(CAUSTIC_SIZE),
        },
        wgpu::Extent3d {
            width: CAUSTIC_SIZE,
            height: CAUSTIC_SIZE,
            depth_or_array_layers: 1,
        },
    );
    texture
}

fn ripple_texture(device: &wgpu::Device, queue: &wgpu::Queue) -> wgpu::Texture {
    let levels = ripple_levels();
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Dive3d ripples"),
        size: wgpu::Extent3d {
            width: CAUSTIC_SIZE,
            height: CAUSTIC_SIZE,
            depth_or_array_layers: 1,
        },
        mip_level_count: levels.len() as u32,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    for (level, texels) in levels.iter().enumerate() {
        let side = (CAUSTIC_SIZE >> level).max(1);
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: level as u32,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            texels,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(side * 4),
                rows_per_image: Some(side),
            },
            wgpu::Extent3d {
                width: side,
                height: side,
                depth_or_array_layers: 1,
            },
        );
    }
    texture
}

/// Per-frame parameters, in the layout of `Globals` in `scene.wesl`.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct Globals {
    camera: [f32; 4],
    view: [f32; 4],
    right: [f32; 4],
    up: [f32; 4],
    out: [f32; 4],
    lamp_origin: [f32; 4],
    sun: [f32; 4],
    water: [f32; 4],
    deep: [f32; 4],
    lamp: [f32; 4],
    levels: [f32; 4],
    world: [f32; 4],
    counts: [f32; 4],
    tint: [f32; 4],
    /// The bake's world origin x/z, and 1/size.
    ice: [f32; 4],
    lights: [[f32; 4]; 8],
    light_colours: [[f32; 4]; 8],
    /// This visit's biome circuit, four legs a vector.
    order: [[f32; 4]; 5],
    /// The biome mix at the window: a, b, w, and how much of the sea there
    /// has daylight above it at all (the surface's brightness from below).
    sky: [f32; 4],
    /// The salon (`world::salon::globals`): its middle, and whether it is
    /// drawn; its along, up and across directions, with its half extents.
    salon: [[f32; 4]; 4],
    /// The seabed's light map ([`FloorLight`]): its middle's x and z, and
    /// half its side, 0 while there is none.
    floor_map: [f32; 4],
}

/// A sea's name, as the places, shots and the readout call it.
pub(crate) fn biome_name(id: usize) -> &'static str {
    match id {
        0 => "shallows",
        1 => "forest",
        2 => "wrecks",
        3 => "atlantis",
        4 => "cave",
        5 => "abyss",
        6 => "arctic",
        7 => "trench",
        8 => "coral",
        9 => "sargasso",
        10 => "vents",
        11 => "brine",
        12 => "bloom",
        13 => "city",
        14 => "meadow",
        15 => "sponges",
        16 => "hole",
        _ => "museum",
    }
}

/// A sea's name as the chart on the glass gives it (`Visual::seas`).
pub(crate) fn sea_title(id: usize) -> &'static str {
    match id {
        0 => "The Shallows",
        1 => "Kelp Forest",
        2 => "The Wrecks",
        3 => "Atlantis",
        4 => "Lava Cave",
        5 => "The Abyss",
        6 => "Polar Ice",
        7 => "The Trench",
        8 => "Coral Garden",
        9 => "Sargasso Sea",
        10 => "The Vents",
        11 => "Brine Flats",
        12 => "The Bloom",
        13 => "Drowned City",
        14 => "Seagrass Meadow",
        15 => "Glass Sponges",
        16 => "Blue Hole",
        _ => "The Museum",
    }
}

pub(crate) struct Nautilus {
    /// What the pipelines were compiled from, for a benchmark to compile
    /// them again with other switches ([`compile`]).
    shader: wgpu::ShaderModule,
    pipeline_layout: wgpu::PipelineLayout,
    colour_format: wgpu::TextureFormat,
    plain: bool,
    /// The switches the pipelines are compiled with.
    switches: u32,
    /// The open water, one pipeline per sky it opens on to (`SKY` in
    /// `scene.wesl`, chosen by [`sky_mode`]).
    backgrounds: Vec<Labelled>,
    /// The mobile-style water, selected by `part::CHEAP_WATER`.
    background_cheap: Labelled,
    /// The caustic-shimmer surface, selected by `part::SHIMMER_WATER`.
    background_shimmer: Labelled,
    terrain_pipeline: Labelled,
    /// Solid models: one pipeline per entry of [`MATERIALS`] and grounded
    /// flag. The city's slots are `None`: it is drawn by `city`.
    models: Vec<Option<Labelled>>,
    /// The same for sealed models, their back faces culled.
    sealed: Vec<Option<Labelled>>,
    /// The city's models, a pipeline for each of their parts
    /// ([`mesh::city`]), the solid ones first, then the sealed.
    city: Vec<Labelled>,
    /// Marks the corners of the sea outside the round window as covered.
    mask: Labelled,
    /// The same, for models fading in or out, which only they may discard.
    /// Only the ice is drawn this way (`kind_of`), so only its slots are
    /// compiled; the rest are `None`.
    fading: Vec<Option<Labelled>>,
    /// Glass: one pipeline per entry of [`GLASS`].
    glass: Vec<Labelled>,
    sprites: Labelled,
    /// The contact shadows, multiplied into the floor under what stands on
    /// it.
    shadows: Labelled,
    /// Pools of lamplight, scaling up what lies under them.
    pools: Labelled,
    shafts: Labelled,
    /// Searchlight beams of other submarines.
    beams: Labelled,
    /// The vents' plumes, one ribbon each.
    plumes: Labelled,
    /// Far coral, as cut-out cards: one pipeline per entry of [`FORMS`].
    impostors: Vec<Labelled>,
    /// The probes of the draws that discard, compiled only when the Pi
    /// estimate counts this thread's draws.
    probes: Option<Probes>,
    globals: wgpu::Buffer,
    group: wgpu::BindGroup,
    /// What the bind group is made of, to make it again when the museum's
    /// paintings come in or go ([`stream`]).
    bindings: Bindings,
    /// The museum's models and paintings, while it is near.
    stream: stream::Stream,
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    /// Per model, its levels of detail, the full one first.
    lods: Vec<Vec<mesh::Lod>>,
    /// Per model, whether its back faces can be culled.
    closed: Vec<bool>,
    /// How far each model reaches (`mesh::Library::reach`).
    reach: Vec<f32>,
    /// The seabed's tiles, a slot of [`terrain::VERTICES`] each, and the
    /// triangles every tile shares.
    ground: wgpu::Buffer,
    ground_indices: wgpu::Buffer,
    ground_count: u32,
    terrain: Terrain,
    /// The tunnel through the cave's massif, and which of its builds
    /// ([`world::Frame::tunnel_version`]) the buffers hold.
    tunnel: wgpu::Buffer,
    tunnel_indices: wgpu::Buffer,
    tunnel_uploaded: Option<u64>,
    instances: wgpu::Buffer,
    /// Kept from frame to frame so sorting the instances allocates nothing:
    /// where each goes, the instances in that order, and the draws over them.
    order: Vec<Staged>,
    staged: Vec<Instance>,
    draws: Vec<Draw>,
    sprite_buffer: wgpu::Buffer,
    sprite_compute: PerItem,
    floor_light: FloorLight,
    /// The instances with their animations' whole-model part folded in
    /// (`cs_pose`), which every model draw reads.
    posed: PerItem,
    colour: wgpu::TextureView,
    /// The sea texture itself, for the full-HD UI layer. The view above is
    /// the same texture when multisampling is off.
    #[allow(dead_code)]
    sea_texture: wgpu::Texture,
    /// The size `sea_texture` and the depth buffer are; `SIZE` is the panel.
    render: u32,
    depth: wgpu::TextureView,
    resolved: wgpu::TextureView,
    /// The static decor's placements, rebuilt when the camera crosses a cell.
    static_cache: StaticCache,
    ice_bake: wgpu::Texture,
    ice_origin: [f32; 2],
    ice_centre: Option<[f32; 2]>,
    ice_visit: Option<u64>,
    voyage: Voyage,
    helm: Helm,
    /// The seabed of the current visit, and the visit it was made for.
    /// Shared with the thread the still scenery is placed on.
    seabed: std::sync::Arc<Seabed>,
    visit: Option<u64>,
    frame: Frame,
    seconds: f64,
    /// Where the window was last drawn from, for [`Visual::whereabouts`].
    pose: Option<Pose>,
    /// Whether the underwater grade runs; `SPOTIFY_ROUND_UNDERWATER`.
    underwater: bool,
    /// Whether the seabed gets the low-poly facet bands; `SPOTIFY_ROUND_LOWPOLY`.
    lowpoly: bool,
    /// Parts of the scene a benchmark leaves out, to see what each costs.
    #[cfg(test)]
    skip: u64,
    /// The individual model groups and sprite kinds a benchmark leaves out
    /// (`DIVE3D_SKIP_EFFECTS`); see [`effect`].
    #[cfg(test)]
    skip_effects: u64,
    /// The scenery elements a benchmark leaves out (`DIVE3D_SKIP_ELEMENTS`,
    /// a mask of `world::element` numbers).
    #[cfg(test)]
    skip_elements: u64,
}

/// The resources of the scene's bind group, kept so it can be made again
/// with the museum's paintings in it or without.
struct Bindings {
    layout: wgpu::BindGroupLayout,
    globals: wgpu::Buffer,
    surfaces: wgpu::TextureView,
    fine: wgpu::TextureView,
    normals: wgpu::TextureView,
    sampler: wgpu::Sampler,
    caustic: wgpu::TextureView,
    ripples: wgpu::TextureView,
    caustic_sampler: wgpu::Sampler,
    ice_bake: wgpu::TextureView,
    light_map: wgpu::TextureView,
    model_light_map: wgpu::TextureView,
}

impl Bindings {
    fn group(&self, device: &wgpu::Device, paintings: &wgpu::TextureView) -> wgpu::BindGroup {
        let view = wgpu::BindingResource::TextureView;
        let entry = |binding, resource| wgpu::BindGroupEntry { binding, resource };
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Dive3d globals"),
            layout: &self.layout,
            entries: &[
                entry(0, self.globals.as_entire_binding()),
                entry(2, view(&self.surfaces)),
                entry(3, wgpu::BindingResource::Sampler(&self.sampler)),
                entry(4, view(&self.caustic)),
                entry(5, wgpu::BindingResource::Sampler(&self.caustic_sampler)),
                entry(12, view(&self.ice_bake)),
                entry(13, view(&self.ripples)),
                entry(14, view(paintings)),
                entry(15, view(&self.fine)),
                entry(16, view(&self.normals)),
                entry(17, view(&self.light_map)),
                entry(19, view(&self.model_light_map)),
            ],
        })
    }
}

/// The materials models get a pipeline of their own for, as `MATERIAL` in
/// `scene.wesl`: plain first, then every solid one of [`world::material`] (the
/// glass ones go through [`GLASS`]). There is no pipeline that reads the
/// material per instance: an unlisted material is a bug, which
/// `every_instance_has_a_pipeline` catches. Each has a second pipeline for
/// models that stand on the seabed (`GROUNDED`).
const MATERIALS: [i32; 10] = [
    0,
    world::material::RELIEF as i32,
    world::material::LAVA as i32,
    world::material::COPPER as i32,
    world::material::VAULT as i32,
    world::material::ICE as i32,
    world::material::GOLD as i32,
    world::material::CITY as i32,
    world::material::KEEL as i32,
    world::material::CANVAS as i32,
];

/// Whether an instance is the polar ice sheet, whose coverage is worked out
/// per pixel and so is always drawn blended with its discard.
fn ice_sheet(i: &Instance) -> bool {
    i.extra[0].round() as i32 == world::material::ICE as i32
}

/// The index into [`MATERIALS`] of the pipeline for an instance.
fn material_slot(i: &Instance) -> usize {
    let material = i.extra[0].round() as i32;
    MATERIALS.iter().position(|&m| m == material).unwrap_or(0)
}

/// The animations models get a pipeline of their own for, as `ANIM` in
/// `scene.wesl`: none, the sway nearly all the reef's life moves with, and
/// the fishes' swim. Everything else is drawn by the last, -1, which reads
/// the kind per instance. A still model's vertex shader is half the length
/// and its binning pass a sixth, and the GPU runs both for every vertex;
/// the fish, the most numerous swimmers, were half the any-kind's cost.
const ANIMS: [i32; 4] = [0, world::anim::SWAY as i32, world::anim::SWIM as i32, -1];

/// The salon's own pipelines (`world::IN_SALON`), after every other model
/// slot: one per entry of [`MATERIALS`], free and still, compiled with
/// `SALON` in `scene.wesl` for those of [`SALON_MATERIALS`] only. Its light
/// in the pipelines every sea's models use cost each of them 300 vertex
/// instructions and the grounded ones their registers, for a room drawn
/// only while the eye crosses it.
const SALON_SLOT: usize = MATERIALS.len() * 2 * ANIMS.len();
const SALON_MATERIALS: [i32; 3] = [
    0,
    world::material::RELIEF as i32,
    world::material::COPPER as i32,
];

/// Whether an instance is part of the salon.
fn in_salon(i: &Instance) -> bool {
    i.extra[1] == world::IN_SALON
}

/// The animation an instance is drawn with once `cs_pose` has folded what
/// moves the whole of it into its matrix: the shell's hinge and the
/// flipper's beat are all of theirs, so they draw as still models; the
/// narwhal keeps only a fluke's beat.
fn posed_kind(kind: i32) -> i32 {
    match kind {
        k if k == world::anim::SHELL as i32 || k == world::anim::FLAP as i32 => 0,
        k if k == world::anim::NARWHAL as i32 => world::anim::FLUKE as i32,
        k => k,
    }
}

/// The index into [`ANIMS`] of the pipeline for an instance.
fn anim_slot(i: &Instance) -> usize {
    let kind = posed_kind(i.anim[0].round() as i32);
    ANIMS
        .iter()
        .position(|&a| a == kind)
        .unwrap_or(ANIMS.len() - 1)
}

/// The translucent models, each with a pipeline of its own for the material
/// (`MATERIAL` in `scene.wesl`: which of `fs_glass`'s paths) and animation
/// (`ANIM`) it has: `(material, anim)`. A glass pipeline that took both from
/// each instance was the largest shader in the dive, 1078 vertex instructions
/// and 506 fragment ones at two threads, for every jellyfish pixel. The order
/// follows the models' own (`mesh::Model`), which the unsorted additive draws
/// keep: added in another order the sums could differ in the last bit.
const GLASS: [(i32, i32); 6] = [
    // The bloom's glass sponges and its sea pens.
    (0, 0),
    (0, world::anim::WRITHE as i32),
    // A medusa's bell, then its arms and fringe, and the comb jelly.
    (world::material::JELLY as i32, world::anim::PULSE as i32),
    // The cave's and the passages' crystals.
    (world::material::CRYSTAL as i32, 0),
    (
        world::material::JELLY_SOFT as i32,
        world::anim::TRAIL as i32,
    ),
    (world::material::COMB as i32, world::anim::GLIDE as i32),
];

/// The index into [`GLASS`] of the pipeline for a translucent instance.
fn glass_slot(i: &Instance) -> usize {
    // The salon's glass, all plain and still, has the last.
    if in_salon(i) {
        return GLASS.len();
    }
    let (material, anim) = (
        i.extra[0].round() as i32,
        posed_kind(i.anim[0].round() as i32),
    );
    GLASS
        .iter()
        .position(|&g| g == (material, anim))
        .unwrap_or(0)
}

/// A model pipeline's label, naming what it was compiled for, so the
/// shader statistics (`deploy/v3d-shaderdb`) say which is which and keep
/// their names when pipelines are added.
fn model_label(kind: &str, material: i32, grounded: f64, anim: i32) -> String {
    let material = match material {
        0 => "plain".to_string(),
        m => format!("material{m}"),
    };
    let ground = if grounded > 0.5 { "grounded" } else { "free" };
    let anim = match anim {
        0 => "still",
        -1 => "any-anim",
        _ => "sway",
    };
    format!("{kind} {material} {ground} {anim}")
}

/// The index into [`MATERIALS`] of a pipeline's material.
fn slot_material(slot: usize) -> usize {
    if slot >= SALON_SLOT {
        return slot - SALON_SLOT;
    }
    slot / (2 * ANIMS.len())
}

/// The pipeline for an instance: its material's, of the pair for things that
/// stand on the seabed or swim free, and of those, its animation's.
fn pipeline_slot(i: &Instance) -> usize {
    if in_salon(i) {
        debug_assert!(i.anim[0] == 0.0, "nothing in the salon moves");
        return SALON_SLOT + material_slot(i);
    }
    // The city has one pipeline set for all of it: nothing there moves or is
    // grounded in the shader's sense (`every_instance_has_a_pipeline`).
    if i.extra[0].round() as i32 == world::material::CITY as i32 {
        return material_slot(i) * 2 * ANIMS.len();
    }
    let grounded = i.extra[1] > 0.5;
    // The grounded pipelines leave the swimmers' animation out (`vs_model`).
    debug_assert!(
        !(grounded
            && [world::anim::PULSE, world::anim::TRAIL, world::anim::GLIDE].contains(&i.anim[0])),
        "a swimming model stands on the seabed"
    );
    (material_slot(i) * 2 + usize::from(grounded)) * ANIMS.len() + anim_slot(i)
}

/// How far off a relief surface's emboss is still drawn: beyond it a joint
/// or a grain is under a pixel, and the plain pipeline draws the same
/// texture for less.
const RELIEF_REACH: f32 = 6.0;

/// The pipeline an instance is drawn with this frame, `depth` ahead of the
/// eye: its own, but a relief surface's plain one once all of it is out of
/// [`RELIEF_REACH`].
fn staged_slot(i: &Instance, depth: f32) -> usize {
    let slot = pipeline_slot(i);
    if i.extra[0] != world::material::RELIEF {
        return slot;
    }
    let size = (0..3)
        .map(|c| (0..3).map(|r| i.rows[r][c] * i.rows[r][c]).sum::<f32>())
        .fold(0.0f32, f32::max)
        .sqrt();
    if depth - size > RELIEF_REACH {
        // The plain material's pipelines come first, the salon's too.
        if slot >= SALON_SLOT {
            SALON_SLOT
        } else {
            slot - material_slot(i) * 2 * ANIMS.len()
        }
    } else {
        slot
    }
}

/// The impostor forms that have a pipeline of their own, as `FORM` in
/// `scene.wesl`: staghorn, table, fingers, the dome and the bush (3 and 4,
/// which share their shape), and the fish.
const FORMS: [i32; 5] = [0, 1, 2, 3, 5];

/// The index into [`FORMS`] of the pipeline for an impostor.
fn form_slot(s: &Sprite) -> usize {
    match s.stretch[1].round() as i32 {
        form @ 0..=2 => form as usize,
        3 | 4 => 3,
        _ => 4,
    }
}

/// What the open water opens on to overhead, as `SKY` in `scene.wesl`: the
/// underside of the water surface while any of it shows through the water
/// straight overhead, where it is nearest and the haze thinnest
/// (`world::UP_CLEAR`), else nothing but the sea: deeper, the surface is
/// neither shaded nor faked.
fn sky_mode(g: &Globals) -> usize {
    let overhead = (-g.camera[1]).max(0.0) * (1.0 - world::UP_CLEAR);
    let sight = world::SIGHT_K / g.water[3].max(1e-6);
    usize::from(world::fog(overhead, sight) < 0.995)
}

/// What of the sea shows (`world::salon::sea_shows`), and whether a thing in
/// it does.
struct Through {
    shows: Option<[f32; 4]>,
    eye: [f32; 3],
    /// The view's edges round it, facing in, through the eye.
    edges: [[f32; 3]; 4],
}

impl Through {
    fn new(pose: &Pose, shows: Option<[f32; 4]>) -> Self {
        let [right, up, out] = pose.basis;
        let [left, low, far, high] = shows.unwrap_or_default().map(|v| v * pose.view);
        let edge = |axis: [f32; 3], sign: f32, at: f32| {
            let long = at.hypot(1.0);
            [0, 1, 2].map(|i| sign * (axis[i] - at * out[i]) / long)
        };
        Self {
            shows,
            eye: pose.pos,
            edges: [
                edge(right, 1.0, left),
                edge(right, -1.0, far),
                edge(up, 1.0, low),
                edge(up, -1.0, high),
            ],
        }
    }

    /// Whether it all shows, as anywhere but in the salon.
    fn whole(&self) -> bool {
        self.shows == Some(world::salon::WHOLE_VIEW)
    }

    /// Whether any of a ball at `p` may show.
    fn sees(&self, p: [f32; 3], radius: f32) -> bool {
        self.shows.is_some()
            && self
                .edges
                .iter()
                .all(|n| (0..3).map(|i| (p[i] - self.eye[i]) * n[i]).sum::<f32>() >= -radius)
    }

    /// The box it shows in, x, y, width and height in a frame `side` pixels
    /// square, with a pixel to spare; empty if nothing does.
    fn pixels(&self, side: f32) -> [u32; 4] {
        let Some([left, low, right, high]) = self.shows else {
            return [0; 4];
        };
        let first = |v: f32| ((0.5 + 0.5 * v) * side - 1.0).floor().clamp(0.0, side) as u32;
        let last = |v: f32| ((0.5 + 0.5 * v) * side + 1.0).ceil().clamp(0.0, side) as u32;
        let (x, y) = (first(left), first(-high));
        [x, y, last(right) - x, last(-low) - y]
    }
}

/// Which pipeline a run of instances is drawn with, in the order they are drawn.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    /// Solid and fully there, and closed: its back faces are culled.
    Sealed,
    /// Solid and fully there.
    Solid,
    /// Solid, fading in or out by coverage.
    Fading,
    /// Translucent: jellyfish, bells, bubbles' shells.
    Glass,
}

/// One instance on its way to the GPU: which draw it joins, how far out it
/// is, and where it is in the frame's lists.
#[derive(Clone, Copy)]
struct Staged {
    kind: Kind,
    slot: u32,
    model: u32,
    lod: u32,
    depth: f32,
    index: u32,
}

/// One draw: a run of instances of one model at one level of detail, all
/// drawn by the same pipeline.
#[derive(Clone, Copy)]
struct Draw {
    kind: Kind,
    /// The pipeline's index, into [`Nautilus::models`] and its siblings.
    slot: usize,
    model: usize,
    lod: usize,
    first: u32,
    count: u32,
    /// How far out its nearest instance is.
    nearest: f32,
}

impl Draw {
    /// Whether it is of the salon, not of the sea outside.
    fn indoors(&self) -> bool {
        match self.kind {
            Kind::Glass => self.slot == GLASS.len(),
            _ => self.slot >= SALON_SLOT,
        }
    }
}

/// The parts of the scene a benchmark can leave out, as bits of `skip`
/// (`DIVE3D_SKIP` in `frame_time`). The bits are the ones the benchmarks have
/// always used; the mask is a `u64` now, so the pass-level switches added for
/// `effect_cost` get bits of their own without renumbering these.
#[cfg_attr(not(test), allow(dead_code))]
mod part {
    pub const SEA: u64 = 1;
    pub const TERRAIN: u64 = 2;
    pub const MODELS: u64 = 4;
    pub const GLASS: u64 = 8;
    pub const SPRITES: u64 = 16;
    pub const LIGHTS: u64 = 32;
    /// Not a part: draw into a quarter of the pixels, the geometry unchanged,
    /// to tell what the fragments cost from what the vertices do.
    pub const QUARTER: u64 = 64;
    /// Not parts either: every texture lookup a flat grey (only in a scene
    /// built [`Nautilus::with_plain_textures`]), and no procedural noise.
    pub const PLAIN_TEXTURES: u64 = 128;
    pub const NO_NOISE: u64 = 256;
    /// Every model at its full detail.
    pub const FULL_DETAIL: u64 = 1024;
    /// Both sun shafts and searchlight beams, as it always has. The two can
    /// also be left out one at a time with [`SUN_SHAFTS`] and [`BEAMS`].
    pub const SHAFTS: u64 = 2048;
    /// Not parts: the cheaper lighting/material paths the shader can switch
    /// to at run time, so a benchmark can price a feature without rebuilding.
    pub const CHEAP_MODELS: u64 = 4096;
    pub const CHEAP_TERRAIN: u64 = 8192;
    pub const CHEAP_BACKGROUND: u64 = 16384;
    /// Every model at its coarsest level: what the geometry would cost if LOD
    /// could take everything, without touching the selection itself.
    pub const COARSE_DETAIL: u64 = 32768;
    /// Not a part: every model draw still bound and issued, with no instance
    /// in it, so the draws' own cost is left alone and the geometry is gone.
    pub const DRAW_CALLS: u64 = 65536;
    /// Not a part: draw the models into a quarter of the pixels, everything
    /// else unchanged, to price the models' fragments against their geometry.
    pub const QUARTER_MODELS: u64 = 1 << 17;
    /// Not a part: leave the open water out, to price its full-screen pass.
    pub const BACKGROUND: u64 = 1 << 18;
    /// The corner mask the shader draws over everything.
    pub const MASK: u64 = 1 << 19;
    /// Models that fade in or out, anywhere in the scene.
    pub const FADING: u64 = 1 << 20;
    /// The shafts of sunlight only (see [`SHAFTS`] for both).
    pub const SUN_SHAFTS: u64 = 1 << 21;
    /// The searchlight beams only (see [`SHAFTS`] for both).
    pub const BEAMS: u64 = 1 << 22;
    /// The tunnel through the cave's massif.
    pub const TUNNEL: u64 = 1 << 23;
    /// The fading models whose coverage is the ice sheet's, worked out per
    /// pixel; and the ones whose coverage is a per-instance fade.
    pub const FADING_ICE: u64 = 1 << 24;
    pub const FADING_PROPS: u64 = 1 << 25;
    /// Opaque draws sorted nearest first across materials, instead of
    /// material-major, without splitting any draw.
    pub const DEPTH_FIRST_DRAWS: u64 = 1 << 26;
    /// The seabed before the opaque models, so the depth test can reject the
    /// models the ground hides.
    pub const TERRAIN_FIRST: u64 = 1 << 27;
    /// Not a part: the mobile-style water shader instead of the full one.
    pub const CHEAP_WATER: u64 = 1 << 28;
    /// Not a part: the caustic-shimmer surface (one fetch, no sines).
    pub const SHIMMER_WATER: u64 = 1 << 29;
    /// Not a part: the underwater grade on models and seabed.
    pub const UNDERWATER_GRADE: u64 = 1 << 30;
    /// Not a part: the low-poly facet shading on the seabed.
    pub const TERRAIN_FACETS: u64 = 1 << 31;
    /// The far coral's cut-out cards.
    pub const IMPOSTORS: u64 = 1 << 32;
    /// The vents' plumes.
    pub const PLUMES: u64 = 1 << 33;
    /// Not a part: the tunnel before the seabed and the models even when the
    /// boat is along its axis (the order it takes everywhere else).
    pub const TUNNEL_FIRST: u64 = 1 << 34;
    /// Not a part: place and draw everything out to where it was drawn before
    /// the seas had a sight (`world::SIGHT`), the haze unchanged, to price
    /// what the cull at the sight saves.
    pub const NO_SIGHT_CULL: u64 = 1 << 35;
    /// The seabed's levels of detail as they were before the sight let them
    /// be finer (`terrain::COARSE_SPACING`).
    pub const COARSE_SEABED: u64 = 1 << 36;
    /// The seabed's sand line following the slope under a grounded model
    /// and the silt drifted against its side that faces the current.
    pub const SEDIMENT: u64 = 1 << 38;
    /// What lies round wrecks, ruins and outcrops: scour pits, planks,
    /// guns, ballast, fallen drums and blocks, scree (`world::DEBRIS`).
    pub const DEBRIS: u64 = 1 << 39;
    /// The wildlife of `world::LIFE` and the shoals and sharks it added to
    /// the older placers (V5): what each sea gained in animals.
    pub const LIFE: u64 = 1 << 40;
    /// The abyss's bioluminescent colonies on its walls and ridges (V10,
    /// `world::abyss_glow`).
    pub const ABYSS_GLOW: u64 = 1 << 41;
    /// The contact shadows under what stands on a floor (`world::Frame::shadow`).
    pub const SHADOWS: u64 = 1 << 42;
    /// The pools of lamplight on the museum's walls and floors
    /// (`world::Frame::pool`).
    pub const POOLS: u64 = 1 << 43;
    /// Not a part: the whole sea is drawn from the salon, not only what its
    /// windows show (`world::salon::sea_shows`), and before the salon.
    pub const WHOLE_SEA: u64 = 1 << 44;
}

/// The individual effects a benchmark can leave out, as bits of
/// `skip_effects` (`DIVE3D_SKIP_EFFECTS` in `frame_time`): one bit for every
/// group of models that can be told apart by [`mesh::Model`], and one for
/// every sprite kind. These are test-only by construction: no production code
/// reads the mask, and the filtering below is all under `cfg(test)`.
///
/// A group is a family of meshes, not a placer: `RUINS` is the four ruin
/// meshes wherever they are drawn. Where one mesh serves several features
/// (`CONES` are forest trunks, stalactites, crinoid arms and the volcano) the
/// group cannot split them, and the table says so.
#[cfg(test)]
mod effect {
    pub const FISH: u64 = 1 << 0;
    /// Kelp beds and the trench's sea pens (both use `Model::Kelp`).
    pub const KELP: u64 = 1 << 1;
    pub const ROCK0: u64 = 1 << 2;
    pub const ROCK1: u64 = 1 << 3;
    pub const ROCK2: u64 = 1 << 4;
    /// Columns, capitals, broken columns and temple pediments: `Shaft`,
    /// `Capital`, `Break` and `Prism`.
    pub const RUINS: u64 = 1 << 5;
    /// `Hull` and `Sail`.
    pub const WRECK: u64 = 1 << 6;
    /// `Cylinder`: wreck masts and yards, fallen ruin drums, trench crinoids
    /// and tube worms.
    pub const CYLINDERS: u64 = 1 << 7;
    /// `Box`: wreck castles and chests, ruin blocks and lintels, penguin
    /// wings, the passage doorway.
    pub const BOXES: u64 = 1 << 8;
    /// `Sphere`: coral and pearl buds, gold, squid eyes, submarine ports and
    /// lanterns, anglerfish bodies.
    pub const SPHERES: u64 = 1 << 9;
    /// `Hex`: the cave's basalt columns and its glass crystals.
    pub const CAVE_HEX: u64 = 1 << 10;
    /// `Cone`: forest trunks and branches, cave stalactites, trench crinoid
    /// arms, the volcano.
    pub const CONES: u64 = 1 << 11;
    /// `Diver`, `DiverHelmet`, `DiverLimb` and `DiverBoot`.
    pub const DIVERS: u64 = 1 << 12;
    pub const SHARKS: u64 = 1 << 13;
    pub const WHALES: u64 = 1 << 14;
    pub const DOLPHINS: u64 = 1 << 15;
    pub const NARWHALS: u64 = 1 << 16;
    pub const PENGUINS: u64 = 1 << 17;
    pub const MANTAS: u64 = 1 << 18;
    pub const TURTLES: u64 = 1 << 19;
    /// The squid's body (`Mantle`); its tentacles are [`TUBES`].
    pub const SQUID: u64 = 1 << 20;
    /// `Tube`: the squid's tentacles.
    pub const TUBES: u64 = 1 << 21;
    /// The jellyfish: its bell (`Bell`), frilled oral arms (`JellyArm`)
    /// and fringe of tentacles (`JellyFringe`), and the comb jellies
    /// (`Comb`).
    pub const JELLYFISH: u64 = 1 << 22;
    pub const SHELLS: u64 = 1 << 23;
    pub const FANS: u64 = 1 << 24;
    pub const STARS: u64 = 1 << 25;
    pub const SPONGES: u64 = 1 << 26;
    /// `Plane`: the sea's surface and the arctic ice sheet.
    pub const PLANES: u64 = 1 << 27;
    /// `Keel`: the arctic ice keels.
    pub const ICE_KEELS: u64 = 1 << 28;
    /// `Submarine` and its `Screw`.
    pub const SUBMARINE: u64 = 1 << 29;
    /// `Capsule`, which no placer currently places.
    pub const CAPSULES: u64 = 1 << 30;
    /// Sprite kind `MOTE`: marine snow and sediment.
    pub const MOTES: u64 = 1 << 31;
    /// Sprite kind `BUBBLE`: hull, screw and penguin bubbles.
    pub const BUBBLES: u64 = 1 << 32;
    /// Sprite kind `GLOW`: light halos, lures, bioluminescence and the like.
    pub const GLOWS: u64 = 1 << 33;
    /// Sprite kind `EMBER`: cave embers, arctic flecks, abyss blinks.
    pub const EMBERS: u64 = 1 << 34;
    /// `Coral`: the branching heads of the coral garden.
    pub const CORALS: u64 = 1 << 35;
    /// `Sargassum`: the weed rafts of the sargasso.
    pub const SARGASSUM: u64 = 1 << 36;
    /// `Tree`: the forest's branching trees.
    pub const TREES: u64 = 1 << 37;
    /// `Vent`: hydrothermal chimneys and the far volcano.
    pub const VENTS: u64 = 1 << 38;
    /// `Tower` and `Rotunda`: the drowned city's towers, near and far.
    pub const TOWERS: u64 = 1 << 39;
    /// `Dome` and `Walkway`: the city's lit glass.
    pub const CITY_GLASS: u64 = 1 << 40;
    /// `Pipework` and `Sign`: the city's pipes and neon signs.
    pub const CITY_WORKS: u64 = 1 << 41;
    /// `Ziggurat`, `Arcade`, `Factory` and `Theatre`: the city's other
    /// buildings.
    pub const CITY_BLOCKS: u64 = 1 << 42;
    /// `Eel` and `Gulper`: morays in the wrecks and reef, gulpers in the
    /// abyss.
    pub const EELS: u64 = 1 << 43;
    /// `Ray`: stingrays on the sand.
    pub const RAYS: u64 = 1 << 44;
    /// `Crab` and `Lobster`: what walks the seabed.
    pub const CRABS: u64 = 1 << 45;
    /// `Seal` and `SeaLion`: under the ice and in the forest.
    pub const SEALS: u64 = 1 << 46;
    /// Atlantis' city plan (V6): `Statue`, `Torso`, `Head`, `Amphora`,
    /// `Trireme`, `Aqueduct`, `Stele`, `Mosaic` and `Lighthouse`; its
    /// elements one by one are `world::element`'s.
    pub const ATLANTIS_PLAN: u64 = 1 << 47;
    /// `Seagrass`: the meadow's grass (V9).
    pub const SEAGRASS: u64 = 1 << 48;
    /// `Mangrove`: the meadow's mangrove roots.
    pub const MANGROVES: u64 = 1 << 49;
    /// `GlassSponge`: the glass-sponge reef.
    pub const GLASS_SPONGES: u64 = 1 << 50;
    /// `HoleWall`: the blue hole's shaft.
    pub const HOLE_WALL: u64 = 1 << 51;
    /// The drowned fort (M3): `FortWall`, `FortTower`, `FortGate`,
    /// `FortEnd` and its `Cannon`.
    pub const FORT: u64 = 1 << 52;
    /// The museum's own (`world::museum`): its streamed specimens, the
    /// whale's skeleton, the canvases, the arches and the minerals.
    pub const MUSEUM: u64 = 1 << 53;

    pub const MODEL_BITS: u64 = ((1 << 31) - 1)
        | CORALS
        | SARGASSUM
        | TREES
        | VENTS
        | TOWERS
        | CITY_GLASS
        | CITY_WORKS
        | CITY_BLOCKS
        | EELS
        | RAYS
        | CRABS
        | SEALS
        | ATLANTIS_PLAN
        | SEAGRASS
        | MANGROVES
        | GLASS_SPONGES
        | HOLE_WALL
        | FORT
        | MUSEUM;
    pub const SPRITE_BITS: u64 = MOTES | BUBBLES | GLOWS | EMBERS;
    pub const ALL: u64 = MODEL_BITS | SPRITE_BITS;

    /// Every model group, named for the `effect_cost` table: what the bit
    /// covers, the models it is made of, and what those models are used for.
    pub const MODEL_GROUPS: &[(&str, u64, &str, &str)] = &[
        ("fish", FISH, "Fish, Angler", "shoals, anglerfish"),
        ("kelp", KELP, "Kelp", "kelp beds"),
        ("rock 0", ROCK0, "Rock0", "boulders, stones, trench lips"),
        ("rock 1", ROCK1, "Rock1", "boulders, stones, trench lips"),
        ("rock 2", ROCK2, "Rock2", "boulders, stones, trench lips"),
        (
            "ruins",
            RUINS,
            "Shaft, Capital, Break, Prism",
            "columns, capitals, broken columns, temple pediments",
        ),
        (
            "wreck",
            WRECK,
            "Hull, Sail, Chest, Barrel, WreckFluyt, WreckGalleon, WreckPinas",
            "galleon hulls and sails, their chests and barrels",
        ),
        (
            "cylinders",
            CYLINDERS,
            "Cylinder",
            "masts and yards, fallen drums, crinoids, tube worms",
        ),
        (
            "boxes",
            BOXES,
            "Box",
            "wreck castles and chests, ruins, penguin wings, doorway",
        ),
        (
            "spheres",
            SPHERES,
            "Sphere",
            "coral buds, pearls, gold, eyes, ports, lanterns",
        ),
        (
            "cave hexes",
            CAVE_HEX,
            "Hex, Crystal, CrystalCluster, Halite, SaltChimney",
            "basalt columns, crystal points and clusters",
        ),
        (
            "cones",
            CONES,
            "Cone, Stalactite",
            "stalactites, ruined spires",
        ),
        (
            "divers",
            DIVERS,
            "Diver, DiverHelmet, DiverLimb, DiverBoot",
            "the walking party",
        ),
        ("sharks", SHARKS, "Shark", "wrecks"),
        ("whales", WHALES, "Whale", "shallows"),
        ("dolphins", DOLPHINS, "Dolphin", "shallows pods"),
        ("narwhals", NARWHALS, "Narwhal", "arctic pods"),
        ("penguins", PENGUINS, "Penguin", "arctic flight"),
        ("mantas", MANTAS, "Manta", "shallows, wrecks, Atlantis"),
        ("turtles", TURTLES, "Turtle", "shallows, forest"),
        ("squid", SQUID, "Mantle", "the abyss's squid body"),
        ("tubes", TUBES, "Tube", "the squid's tentacles"),
        (
            "jellyfish",
            JELLYFISH,
            "Bell, JellyArm, JellyFringe, Comb",
            "drifting jellyfish, their arms and tentacles, and comb jellies",
        ),
        (
            "shells",
            SHELLS,
            "Shell, Mussels",
            "clams, pearls and seep mussels",
        ),
        (
            "fans",
            FANS,
            "Fan, SeaPen, Crinoid",
            "sea fans, sea pens and crinoids",
        ),
        ("stars", STARS, "Star", "starfish"),
        ("sponges", SPONGES, "Sponge", "sponges"),
        (
            "coral",
            CORALS,
            "Coral, CoralTable, CoralFinger, CoralBush, CoralBrain, Anemone, SeaWhip",
            "the reef's branching, table, finger, bush and brain corals, anemones and sea whips",
        ),
        ("sargassum", SARGASSUM, "Sargassum", "sargasso weed rafts"),
        ("trees", TREES, "Tree", "the forest's branching trees"),
        (
            "vents",
            VENTS,
            "Vent",
            "hydrothermal chimneys, the far volcano",
        ),
        (
            "towers",
            TOWERS,
            "Tower, Rotunda",
            "the drowned city's square and round towers",
        ),
        (
            "city glass",
            CITY_GLASS,
            "Dome, Walkway",
            "the drowned city's domes and glass walkways",
        ),
        (
            "city works",
            CITY_WORKS,
            "Pipework, Sign",
            "the drowned city's pipes and neon signs",
        ),
        (
            "city blocks",
            CITY_BLOCKS,
            "Ziggurat, Arcade, Factory, Theatre",
            "the drowned city's stepped hall, arcade, works and picture palace",
        ),
        (
            "eels",
            EELS,
            "Eel, Gulper",
            "morays in wrecks, reef and ruins; gulper eels in the abyss",
        ),
        (
            "rays",
            RAYS,
            "Ray",
            "stingrays on the shallows' and reef's sand",
        ),
        (
            "crabs",
            CRABS,
            "Crab, Lobster",
            "crabs at the vents, brine and trench; lobsters at wrecks and ruins",
        ),
        (
            "seals",
            SEALS,
            "Seal, SeaLion",
            "seals under the ice, sea lions in the forest",
        ),
        (
            "atlantis plan",
            ATLANTIS_PLAN,
            "Statue, Torso, Head, BronzeShark, BronzeRay, BronzeWhale, Amphora, Trireme, Aqueduct, Stele, Mosaic, Lighthouse",
            "Atlantis' statues, colossus, harbour, aqueduct, stelae, mosaics, lighthouse",
        ),
        (
            "fort",
            FORT,
            "FortWall, FortTower, FortGate, FortEnd, Cannon",
            "the drowned fort above the wrecks and its cannon",
        ),
        ("seagrass", SEAGRASS, "Seagrass", "the meadow's seagrass"),
        (
            "mangroves",
            MANGROVES,
            "Mangrove, Mangrove1, Mangrove2",
            "the meadow's mangrove roots",
        ),
        (
            "glass sponges",
            GLASS_SPONGES,
            "GlassSponge",
            "the glass-sponge reef",
        ),
        ("hole wall", HOLE_WALL, "HoleWall", "the blue hole's shaft"),
        (
            "museum",
            MUSEUM,
            "Mammoth, GroundSloth, Triceratops, Megalodon, Archaeopteryx, WalrusWhale, PilotWhale, Tortoise, Porcupinefish, Murex, Diplocaulus, StegosaurusSpike, Dinictis, Trilobite, DeerSkull, KingCrab, Allosaurus, Seadragon, SharkJaws, Isthminia, Archaeotherium, Hesperocyon, Diademodon, Meniscotherium, Merycoidodon, Albertocetus, Arktocara, Neopteroplax, ElephantMolar, GloryOfTheSea, HarpShell, Cowfish, SlipperLobster, LonghornBeetle, SmilodonTooth, CockscombOyster, SeaLily, CauliflowerCoral, BlueStarfish, StaghornCoral, SunflowerStar, WhaleSkeleton, Canvas, MuseumArch, Pyrite, Bismuth, Malachite, Geode, Tourmaline",
            "the museum's specimens, paintings, arches and minerals",
        ),
        ("planes", PLANES, "Plane", "sea surface, ice sheet"),
        ("ice keels", ICE_KEELS, "Keel", "arctic ice keels"),
        (
            "submarine",
            SUBMARINE,
            "Submarine, Screw",
            "the sister boat",
        ),
        ("capsules", CAPSULES, "Capsule", "unplaced"),
    ];

    /// Every sprite kind, named for the `effect_cost` table.
    pub const SPRITE_GROUPS: &[(&str, u64, &str)] = &[
        (
            "motes",
            MOTES,
            "sprite kind 0 (MOTE): marine snow, sediment",
        ),
        (
            "bubbles",
            BUBBLES,
            "sprite kind 1 (BUBBLE): diver helmets, screw wakes, penguins",
        ),
        (
            "glows",
            GLOWS,
            "sprite kind 2 (GLOW): halos, lures, bioluminescence",
        ),
        (
            "embers",
            EMBERS,
            "sprite kind 3 (EMBER): cave, arctic, abyss",
        ),
    ];
}

/// The bit of [`effect`] that leaves `model` out, by [`mesh::Model`] variant.
/// Every variant is listed, so adding a model without a group is a build
/// error rather than a silently unmeasurable effect.
#[cfg(test)]
fn model_bit(model: usize) -> u64 {
    use mesh::Model;
    match Model::ALL[model] {
        Model::Fish | Model::Angler => effect::FISH,
        Model::Kelp => effect::KELP,
        Model::Rock0 => effect::ROCK0,
        Model::Rock1 => effect::ROCK1,
        Model::Rock2 => effect::ROCK2,
        Model::Shaft | Model::Capital | Model::Break | Model::Prism => effect::RUINS,
        Model::Hull
        | Model::Sail
        | Model::Chest
        | Model::Barrel
        | Model::WreckFluyt
        | Model::WreckGalleon
        | Model::WreckPinas => effect::WRECK,
        Model::Cylinder => effect::CYLINDERS,
        Model::Box => effect::BOXES,
        Model::Sphere => effect::SPHERES,
        Model::Hex
        | Model::Crystal
        | Model::CrystalCluster
        | Model::Halite
        | Model::SaltChimney => effect::CAVE_HEX,
        Model::Cone | Model::Stalactite => effect::CONES,
        Model::Diver | Model::DiverHelmet | Model::DiverLimb | Model::DiverBoot => effect::DIVERS,
        Model::Shark => effect::SHARKS,
        Model::Whale => effect::WHALES,
        Model::Dolphin => effect::DOLPHINS,
        Model::Narwhal => effect::NARWHALS,
        Model::Penguin => effect::PENGUINS,
        Model::Manta => effect::MANTAS,
        Model::Turtle => effect::TURTLES,
        Model::Mantle => effect::SQUID,
        Model::Tube => effect::TUBES,
        Model::Bell | Model::JellyArm | Model::JellyFringe | Model::Comb => effect::JELLYFISH,
        Model::Shell | Model::Mussels => effect::SHELLS,
        Model::Fan | Model::SeaPen | Model::Crinoid => effect::FANS,
        Model::Star | Model::Urchin | Model::Cucumber => effect::STARS,
        Model::Sponge => effect::SPONGES,
        Model::Coral
        | Model::CoralTable
        | Model::CoralFinger
        | Model::CoralBush
        | Model::CoralBrain
        | Model::Anemone
        | Model::SeaWhip => effect::CORALS,
        Model::Sargassum => effect::SARGASSUM,
        Model::Tree => effect::TREES,
        Model::Vent | Model::Volcano => effect::VENTS,
        Model::Plane => effect::PLANES,
        Model::Keel => effect::ICE_KEELS,
        Model::Submarine | Model::Screw => effect::SUBMARINE,
        Model::Capsule => effect::CAPSULES,
        Model::Tower | Model::Rotunda => effect::TOWERS,
        Model::Dome | Model::Walkway => effect::CITY_GLASS,
        Model::Pipework | Model::Sign => effect::CITY_WORKS,
        Model::Ziggurat | Model::Arcade | Model::Factory | Model::Theatre => effect::CITY_BLOCKS,
        Model::Eel | Model::Gulper => effect::EELS,
        Model::Ray => effect::RAYS,
        Model::Crab | Model::Lobster => effect::CRABS,
        Model::Seal | Model::SeaLion => effect::SEALS,
        Model::Statue
        | Model::Torso
        | Model::Head
        | Model::BronzeShark
        | Model::BronzeRay
        | Model::BronzeWhale
        | Model::Amphora
        | Model::Trireme
        | Model::Aqueduct
        | Model::Stele
        | Model::Mosaic
        | Model::Lighthouse => effect::ATLANTIS_PLAN,
        Model::FortWall | Model::FortTower | Model::FortGate | Model::FortEnd | Model::Cannon => {
            effect::FORT
        }
        Model::Seagrass => effect::SEAGRASS,
        Model::Mangrove | Model::Mangrove1 | Model::Mangrove2 => effect::MANGROVES,
        Model::GlassSponge => effect::GLASS_SPONGES,
        Model::HoleWall => effect::HOLE_WALL,
        _ => effect::MUSEUM,
    }
}

/// The bit of [`effect`] that leaves a sprite out, by the kind `world` writes
/// into the fourth component of its tint (0 mote, 1 bubble, 2 glow, 3 ember).
/// An unknown kind gets no bit, so it is never hidden by accident.
#[cfg(test)]
fn sprite_bit(kind: f32) -> u64 {
    match kind.round() as i32 {
        0 => effect::MOTES,
        1 => effect::BUBBLES,
        2 => effect::GLOWS,
        3 => effect::EMBERS,
        _ => 0,
    }
}

/// Whether an effect bit hides `model` from staging. A constant `false`
/// outside the tests, so the filter it feeds disappears in production.
#[cfg(test)]
fn hides_model(mask: u64, model: usize) -> bool {
    mask & model_bit(model) != 0
}

#[inline]
#[cfg(not(test))]
fn hides_model(_mask: u64, _model: usize) -> bool {
    false
}

/// Shader switches, compiled into every pipeline as `SWITCHES` (see `debug` in
/// `scene.wesl`), and the extra variant that changes the sampler.
#[cfg_attr(not(test), allow(dead_code))]
mod shader_switch {
    pub const NO_NOISE: u32 = 2;
    pub const CHEAP_MODELS: u32 = 4;
    pub const CHEAP_TERRAIN: u32 = 8;
    pub const CHEAP_BACKGROUND: u32 = 16;
    /// The underwater grade in `fs_model` and `fs_terrain`.
    pub const UNDERWATER_GRADE: u32 = 32;
    /// The low-poly facet bands in `fs_terrain`.
    pub const TERRAIN_FACETS: u32 = 64;
    /// No sand line on slopes nor silt drifts in `vs_model`.
    pub const NO_SEDIMENT: u32 = 256;
}

/// Every render pipeline the scene draws with, compiled for one set of
/// shader switches.
struct Pipelines {
    backgrounds: Vec<Labelled>,
    background_cheap: Labelled,
    background_shimmer: Labelled,
    terrain: Labelled,
    models: Vec<Option<Labelled>>,
    sealed: Vec<Option<Labelled>>,
    city: Vec<Labelled>,
    mask: Labelled,
    fading: Vec<Option<Labelled>>,
    glass: Vec<Labelled>,
    sprites: Labelled,
    /// The contact shadows, multiplied into the floor under what stands on
    /// it.
    shadows: Labelled,
    /// Pools of lamplight, scaling up what lies under them.
    pools: Labelled,
    shafts: Labelled,
    beams: Labelled,
    plumes: Labelled,
    impostors: Vec<Labelled>,
    probes: Option<Probes>,
}

/// How far the seabed's light map reaches from its middle, either way: the
/// longest sight of any sea (`world::SIGHT`), beyond which the floor is all
/// haze.
const FLOOR_MAP_HALF: f32 = 16.0;
/// The light map's side in texels: a quarter of a unit each, the spacing of
/// the seabed's middle level. A map as fine as the finest level (0.06) cost
/// sixteen times as much to light: a jelly's reach covers thousands of its
/// texels, against a few hundred vertices of the seabed under it.
const FLOOR_MAP_SIZE: u32 = 128;
/// A light as `vs_light_splat` takes it: where it is and its range, its
/// colour and flicker phase, and how low it is ([`world::Light::low`]).
type OnMap = [f32; 9];

/// The most point lights the map takes in a frame.
const MAX_FLOOR_LIGHTS: usize = 1024;
const FLOOR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

/// The point lights on the seabed, worked out once a frame into a map of
/// the floor round the boat, which `vs_terrain` reads (`floor_light` in
/// `scene.wesl`) in place of a loop over the four nearest lights at every
/// vertex: the seabed's tiles drawn from above into `floor` (height and
/// normal), then each light as a square over its reach, adding its light to
/// every texel of the floor under it. The cost is the lights' footprints, not
/// the vertices, and every light counts. The floor is drawn again only when
/// the map moves a texel or its tiles change; the lights, every frame.
struct FloorLight {
    floor_view: wgpu::TextureView,
    light_view: wgpu::TextureView,
    /// The low lights alone ([`world::Light::low`]), for the models, and
    /// the floor's height under them in alpha (`model_floor_light`).
    model_view: wgpu::TextureView,
    floor_pipeline: wgpu::RenderPipeline,
    splat_pipeline: wgpu::RenderPipeline,
    /// The globals and the floor, for the lights: the scene's own group
    /// binds the light map they draw into.
    splat_group: wgpu::BindGroup,
    lights: wgpu::Buffer,
    /// This frame's lights, as `vs_light_splat` takes them.
    on_map: Vec<OnMap>,
    /// The middle and the tiles `floor` holds, and whether a tile has been
    /// rebuilt since it was drawn.
    floor_at: [f32; 2],
    floor_tiles: Vec<u32>,
    stale: bool,
}

impl FloorLight {
    /// The map's middle: the window's x and z, on the map's texel grid, so a
    /// light falls on the same texels from frame to frame as the boat moves.
    fn middle(cam: [f32; 3]) -> [f32; 2] {
        let texel = 2.0 * FLOOR_MAP_HALF / FLOOR_MAP_SIZE as f32;
        [
            (cam[0] / texel).round() * texel,
            (cam[2] / texel).round() * texel,
        ]
    }

    /// `layout` is the scene's bind group layout, which the floor's pass
    /// draws with.
    fn new(
        device: &wgpu::Device,
        shader: &wgpu::ShaderModule,
        layout: &wgpu::BindGroupLayout,
        globals: &wgpu::Buffer,
    ) -> Self {
        let usage = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING;
        let floor_view = target_view(
            device,
            "Dive3d floor map",
            FLOOR_MAP_SIZE,
            FLOOR_FORMAT,
            1,
            usage,
        );
        let light_view = target_view(
            device,
            "Dive3d light map",
            FLOOR_MAP_SIZE,
            FLOOR_FORMAT,
            1,
            usage,
        );
        let model_view = target_view(
            device,
            "Dive3d model light map",
            FLOOR_MAP_SIZE,
            FLOOR_FORMAT,
            1,
            usage,
        );
        let splat_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Dive3d light map"),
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
                    binding: 18,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let splat_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Dive3d light map"),
            layout: &splat_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: globals.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 18,
                    resource: wgpu::BindingResource::TextureView(&floor_view),
                },
            ],
        });
        let pipeline = |label: &str,
                        layout: &wgpu::BindGroupLayout,
                        vs: &str,
                        fs: &str,
                        buffer: wgpu::VertexBufferLayout,
                        targets: &[Option<wgpu::ColorTargetState>]| {
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(label),
                bind_group_layouts: &[Some(layout)],
                immediate_size: 0,
            });
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: shader,
                    entry_point: Some(vs),
                    buffers: &[Some(buffer)],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: shader,
                    entry_point: Some(fs),
                    targets,
                    compilation_options: Default::default(),
                }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let floor_pipeline = pipeline(
            "Dive3d floor map",
            layout,
            "vs_floor_map",
            "fs_floor_map",
            wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<terrain::Point>() as u64,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3],
            },
            &[Some(FLOOR_FORMAT.into())],
        );
        let add = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Add,
        };
        let splat_pipeline = pipeline(
            "Dive3d light map",
            &splat_layout,
            "vs_light_splat",
            "fs_light_splat",
            wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<OnMap>() as u64,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4, 2 => Float32],
            },
            &[
                // Every light, for the seabed; its alpha is never read.
                Some(wgpu::ColorTargetState {
                    format: FLOOR_FORMAT,
                    blend: Some(wgpu::BlendState {
                        color: add,
                        alpha: add,
                    }),
                    write_mask: wgpu::ColorWrites::COLOR,
                }),
                // The low lights, for the models, and in alpha the floor's
                // height, which each light over a texel writes alike.
                Some(wgpu::ColorTargetState {
                    format: FLOOR_FORMAT,
                    blend: Some(wgpu::BlendState {
                        color: add,
                        alpha: wgpu::BlendComponent::REPLACE,
                    }),
                    write_mask: wgpu::ColorWrites::ALL,
                }),
            ],
        );
        let lights = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Dive3d light map lights"),
            size: (MAX_FLOOR_LIGHTS * std::mem::size_of::<OnMap>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            floor_view,
            light_view,
            model_view,
            floor_pipeline,
            splat_pipeline,
            splat_group,
            lights,
            on_map: Vec::new(),
            floor_at: [f32::NAN; 2],
            floor_tiles: Vec::new(),
            stale: true,
        }
    }

    /// The lights whose reach falls on the map round `middle`, as
    /// `vs_light_splat` takes them; written for this frame. Returns how many.
    fn upload(&mut self, queue: &wgpu::Queue, [x, z]: [f32; 2], lights: &[world::Light]) -> u32 {
        self.on_map.clear();
        self.on_map.extend(
            lights
                .iter()
                .filter(|l| {
                    let reach = FLOOR_MAP_HALF + 4.0 * l.range;
                    (l.pos[0] - x).abs() < reach && (l.pos[2] - z).abs() < reach
                })
                .take(MAX_FLOOR_LIGHTS)
                .map(|l| {
                    let [x, y, z] = l.pos;
                    let [r, g, b] = l.colour;
                    [x, y, z, l.range, r, g, b, l.phase, l.low]
                }),
        );
        queue.write_buffer(&self.lights, 0, bytemuck::cast_slice(&self.on_map));
        self.on_map.len() as u32
    }

    /// The seabed's tiles were rebuilt: the floor drawn may be out of date.
    fn rebuilt(&mut self) {
        self.stale = true;
    }

    /// The floor this frame's map stands on: its middle and the seabed's
    /// tiles under it. Whether it must be drawn again for them, which the
    /// caller then does (`encode`).
    fn floor(&mut self, middle: [f32; 2], tiles: Vec<u32>) -> bool {
        let redraw = self.stale || middle != self.floor_at || tiles != self.floor_tiles;
        self.stale = false;
        self.floor_at = middle;
        self.floor_tiles = tiles;
        redraw
    }

    /// The floor under the map, if `redraw` (in the scene's `group`, from
    /// `ground`, indexed by `indices`), then this frame's lights on it.
    fn encode(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        redraw: bool,
        group: &wgpu::BindGroup,
        ground: &wgpu::Buffer,
        indices: &wgpu::Buffer,
    ) {
        let attachment = |view| {
            Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })
        };
        if redraw {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Dive3d floor map"),
                color_attachments: &[attachment(&self.floor_view)],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.floor_pipeline);
            pass.set_bind_group(0, group, &[]);
            draw_tiles(
                &mut pass,
                ground,
                indices,
                terrain::GRID_INDICES,
                &self.floor_tiles,
                "Dive3d floor map",
            );
        }
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Dive3d light map"),
            color_attachments: &[attachment(&self.light_view), attachment(&self.model_view)],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.splat_pipeline);
        pass.set_bind_group(0, &self.splat_group, &[]);
        pass.set_vertex_buffer(0, self.lights.slice(..));
        let lights = self.on_map.len() as u32;
        crate::gpu::counted_draw(&mut pass, "Dive3d light map", 0, 0..6, 0..lights);
    }
}

/// Draws the seabed's `tiles` from `ground`, the first `count` of each one's
/// indices (all of [`terrain::indices`], or only the grid's), under `label`.
fn draw_tiles(
    pass: &mut wgpu::RenderPass,
    ground: &wgpu::Buffer,
    indices: &wgpu::Buffer,
    count: u32,
    tiles: &[u32],
    label: &str,
) {
    pass.set_vertex_buffer(0, ground.slice(..));
    pass.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
    for &slot in tiles {
        let base = slot as i32 * terrain::VERTICES as i32;
        crate::gpu::counted(pass, label, 0, |pass| {
            pass.draw_indexed(0..count, base, 0..1)
        });
    }
}

/// A square 2D texture `size` texels a side, one level, and its view.
fn target_view(
    device: &wgpu::Device,
    label: &str,
    size: u32,
    format: wgpu::TextureFormat,
    samples: u32,
    usage: wgpu::TextureUsages,
) -> wgpu::TextureView {
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width: size,
                height: size,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: samples,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage,
            view_formats: &[],
        })
        .create_view(&wgpu::TextureViewDescriptor::default())
}

/// Work done once a frame for each item of a buffer, by a compute entry of
/// `scene.wesl` reading the buffer (group 1, binding 0) and writing `drawn`
/// (binding 1), which the draws take in its place: what the vertex shader
/// worked out for every vertex, and twice on the Pi (its binning runs the
/// vertex shader too), that is the same for all of an item's vertices.
///
/// - `cs_sprites`: each sprite's path, light and fade, which were the whole
///   of `vs_sprite` at each of its six corners; it now places the corners.
/// - `cs_pose`: what of each model instance's animation moves the whole of
///   it, folded into its matrix.
struct PerItem {
    pipeline: wgpu::ComputePipeline,
    group: [wgpu::BindGroup; 2],
    /// The items as drawn.
    drawn: wgpu::Buffer,
}

impl PerItem {
    const WORKGROUP: u32 = 64;

    fn new(
        device: &wgpu::Device,
        shader: &wgpu::ShaderModule,
        globals: &wgpu::Buffer,
        items: &wgpu::Buffer,
        label: &str,
        entry: &str,
    ) -> Self {
        let storage = |binding, read_only| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let layouts = [
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(label),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                }],
            }),
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(label),
                entries: &[storage(0, true), storage(1, false)],
            }),
        ];
        let drawn = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: items.size(),
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        });
        let group = [
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(label),
                layout: &layouts[0],
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: globals.as_entire_binding(),
                }],
            }),
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(label),
                layout: &layouts[1],
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: items.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: drawn.as_entire_binding(),
                    },
                ],
            }),
        ];
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some(label),
            bind_group_layouts: &[Some(&layouts[0]), Some(&layouts[1])],
            immediate_size: 0,
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some(label),
            layout: Some(&layout),
            module: shader,
            entry_point: Some(entry),
            compilation_options: Default::default(),
            cache: None,
        });
        Self {
            pipeline,
            group,
            drawn,
        }
    }

    /// Work out the first `count` items.
    fn dispatch(&self, encoder: &mut wgpu::CommandEncoder, count: u32) {
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: None,
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.group[0], &[]);
        pass.set_bind_group(1, &self.group[1], &[]);
        pass.dispatch_workgroups(count.div_ceil(Self::WORKGROUP), 1, 1);
    }
}

/// A pipeline with its label, under which the Pi estimate counts its draws
/// (`gpu::counted_draw`); it derefs to the pipeline.
struct Labelled {
    pipeline: wgpu::RenderPipeline,
    label: String,
}

impl std::ops::Deref for Labelled {
    type Target = wgpu::RenderPipeline;

    fn deref(&self) -> &wgpu::RenderPipeline {
        &self.pipeline
    }
}

/// For the Pi estimate: a probe (`gpu::probe_draw`) for each pipeline whose
/// shader can discard. The V3D runs a discarding shader to the end for
/// every pixel it covers, which the count of the pixels it kept would miss.
struct Probes {
    /// Per slot of `fading`.
    fading: Vec<Option<Labelled>>,
    sprites: Labelled,
    /// Per entry of [`FORMS`].
    impostors: Vec<Labelled>,
}

/// The switches the kiosk's own look flags set, `SPOTIFY_ROUND_UNDERWATER`
/// and `SPOTIFY_ROUND_LOWPOLY`: fixed for the process, so compiled in.
fn look_switches(underwater: bool, lowpoly: bool) -> u32 {
    let mut switches = 0;
    if underwater {
        switches |= shader_switch::UNDERWATER_GRADE;
    }
    if lowpoly {
        switches |= shader_switch::TERRAIN_FACETS;
    }
    switches
}

/// Compile the scene's pipelines with `switches` (`SWITCHES` in
/// `scene.wesl`, bits of [`shader_switch`]) fixed in every one of them: a
/// switch is compiled in or out, never tested per pixel, so the kiosk's
/// shaders carry none of the benchmarks' alternatives in their registers.
fn compile(
    gpu: &Graphics,
    shader: &wgpu::ShaderModule,
    pipeline_layout: &wgpu::PipelineLayout,
    colour: wgpu::TextureFormat,
    plain: bool,
    switches: u32,
) -> Pipelines {
    let device = &gpu.device;
    let model_attributes = wgpu::vertex_attr_array![
        0 => Float32x3, 1 => Snorm8x4, 2 => Unorm8x4, 3 => Float16x2,
    ];
    let instance_attributes = wgpu::vertex_attr_array![
        4 => Float32x4, 5 => Float32x4, 6 => Float32x4, 7 => Float32x4, 8 => Float32x4, 9 => Float32x4,
        10 => Float32x4, 11 => Float32x4,
    ];
    let terrain_attributes = wgpu::vertex_attr_array![
        0 => Float32x3, 1 => Float32x3, 2 => Float32x4, 3 => Float32x4, 4 => Float32x4
    ];
    let sprite_attributes =
        wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4, 2 => Float32x4];
    let model_buffers = [
        Some(wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<mesh::Packed>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &model_attributes,
        }),
        Some(wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Instance>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &instance_attributes,
        }),
    ];
    let terrain_buffers = [Some(wgpu::VertexBufferLayout {
        array_stride: std::mem::size_of::<terrain::Point>() as u64,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &terrain_attributes,
    })];
    let sprite_buffers = [Some(wgpu::VertexBufferLayout {
        array_stride: std::mem::size_of::<Sprite>() as u64,
        step_mode: wgpu::VertexStepMode::Instance,
        attributes: &sprite_attributes,
    })];
    let additive = wgpu::BlendState {
        color: wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Add,
        },
        alpha: wgpu::BlendComponent::OVER,
    };
    let pipeline = |label: &str,
                    vs,
                    fs,
                    buffers: &[Option<wgpu::VertexBufferLayout>],
                    blend: Option<wgpu::BlendState>,
                    write_depth: bool,
                    compare: wgpu::CompareFunction,
                    coverage: bool,
                    write_alpha: bool,
                    constants: &[(&str, f64)],
                    cull: Option<wgpu::Face>| Labelled {
        label: label.to_string(),
        pipeline: device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(label),
            layout: Some(pipeline_layout),
            vertex: wgpu::VertexState {
                module: shader,
                entry_point: Some(vs),
                buffers,
                // The material too, which the tunnel's vertices are read
                // by (`vs_model`).
                compilation_options: wgpu::PipelineCompilationOptions {
                    constants: &[constants, &[("SWITCHES", f64::from(switches))]].concat(),
                    ..Default::default()
                },
            },
            fragment: Some(wgpu::FragmentState {
                module: shader,
                entry_point: Some(fs),
                targets: &[Some(wgpu::ColorTargetState {
                    format: colour,
                    blend,
                    // The sea is handed to Slint with its alpha channel:
                    // fading models blend their coverage as alpha, but
                    // must leave the channel opaque behind them.
                    write_mask: if write_alpha {
                        wgpu::ColorWrites::ALL
                    } else {
                        wgpu::ColorWrites::COLOR
                    },
                })],
                compilation_options: wgpu::PipelineCompilationOptions {
                    constants: &[
                        constants,
                        &[
                            ("PLAIN_TEXTURES", f64::from(u8::from(plain))),
                            ("SWITCHES", f64::from(switches)),
                        ],
                    ]
                    .concat(),
                    ..Default::default()
                },
            }),
            // Fins, sails and fronds are single sheets: only sealed models
            // are culled. The view's basis mirrors the screen, so what
            // faces the camera turns clockwise on it.
            primitive: wgpu::PrimitiveState {
                front_face: wgpu::FrontFace::Cw,
                cull_mode: cull,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH,
                depth_write_enabled: Some(write_depth),
                depth_compare: Some(compare),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: SAMPLES,
                // Fading models out by coverage while multisampled; at one
                // sample the fragment shader blends them into the water.
                alpha_to_coverage_enabled: coverage && MULTISAMPLED,
                ..Default::default()
            },
            multiview_mask: None,
            cache: gpu.pipeline_cache(),
        }),
    };
    // Depth is reversed — near at 1, far toward 0 — for precision far out.
    let nearer = wgpu::CompareFunction::Greater;
    let backgrounds = (0..2)
        .map(|sky| {
            pipeline(
                "Dive3d water",
                "vs_background",
                "fs_background",
                &[],
                None,
                false,
                // Only where the depth is still the clear value: nothing drawn.
                wgpu::CompareFunction::GreaterEqual,
                false,
                true,
                &[("SKY", f64::from(sky))],
                None,
            )
        })
        .collect();
    let background_cheap = pipeline(
        "Dive3d water, cheap",
        "vs_background",
        "fs_background_cheap",
        &[],
        None,
        false,
        wgpu::CompareFunction::GreaterEqual,
        false,
        true,
        &[],
        None,
    );
    let background_shimmer = pipeline(
        "Dive3d water, shimmer",
        "vs_background",
        "fs_background_shimmer",
        &[],
        None,
        false,
        wgpu::CompareFunction::GreaterEqual,
        false,
        true,
        &[],
        None,
    );
    let terrain = pipeline(
        "Dive3d seabed",
        "vs_terrain",
        "fs_terrain",
        &terrain_buffers,
        None,
        true,
        nearer,
        false,
        true,
        &[],
        None,
    );
    // Models that are fully there, compiled without the discard so the GPU
    // can skip whatever is hidden before shading it; and those fading in or
    // out, which are blended over what is behind them, back to front.
    // Each in a pipeline per material and grounded flag.
    let per_material =
        |label, coverage, fading: f64, blend: Option<wgpu::BlendState>, write_depth: bool, cull| {
            let mut pipelines = Vec::with_capacity(MATERIALS.len() * 2 * ANIMS.len());
            for &material in &MATERIALS {
                for grounded in [0.0, 1.0] {
                    for &anim in &ANIMS {
                        // The city has its own set; the ice and its keels
                        // hang from the pack and never stand on the seabed.
                        // A painting hangs on a wall, still.
                        let canvas = material == world::material::CANVAS as i32;
                        if material == world::material::CITY as i32
                            || ((material == world::material::ICE as i32
                                || material == world::material::KEEL as i32)
                                && grounded > 0.5)
                            || (canvas && (grounded > 0.5 || anim != 0))
                        {
                            pipelines.push(None);
                            continue;
                        }
                        pipelines.push(Some(pipeline(
                            &model_label(label, material, grounded, anim),
                            "vs_model",
                            // The tunnel has a fragment shader of its own.
                            if material == world::material::VAULT as i32 && fading == 0.0 {
                                "fs_vault"
                            } else if canvas {
                                "fs_canvas"
                            } else {
                                "fs_model"
                            },
                            &model_buffers,
                            blend,
                            write_depth,
                            nearer,
                            coverage,
                            fading == 0.0,
                            &[
                                ("FADING", fading),
                                (
                                    "FADE_OPAQUE",
                                    f64::from(u8::from(blend.is_none() && write_depth)),
                                ),
                                ("MATERIAL", f64::from(material)),
                                ("GROUNDED", grounded),
                                ("ANIM", f64::from(anim)),
                            ],
                            cull,
                        )));
                    }
                }
            }
            for &material in &MATERIALS {
                pipelines.push(SALON_MATERIALS.contains(&material).then(|| {
                    pipeline(
                        &format!("{} salon", model_label(label, material, 0.0, 0)),
                        "vs_model",
                        if fading == 0.0 && blend.is_none() {
                            "fs_salon"
                        } else {
                            "fs_model"
                        },
                        &model_buffers,
                        blend,
                        write_depth,
                        nearer,
                        coverage,
                        fading == 0.0,
                        &[
                            ("FADING", fading),
                            (
                                "FADE_OPAQUE",
                                f64::from(u8::from(blend.is_none() && write_depth)),
                            ),
                            ("MATERIAL", f64::from(material)),
                            // Nothing in it moves.
                            ("ANIM", 0.0),
                            ("SALON", 1.0),
                        ],
                        cull,
                    )
                }));
            }
            pipelines
        };
    let blend = wgpu::BlendState {
        color: wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::SrcAlpha,
            dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
            operation: wgpu::BlendOperation::Add,
        },
        alpha: wgpu::BlendComponent::REPLACE,
    };
    let models = per_material("Dive3d models", false, 0.0, None, true, None);
    let sealed = per_material(
        "Dive3d sealed models",
        false,
        0.0,
        None,
        true,
        Some(wgpu::Face::Back),
    );
    // The drowned city, a pipeline for each part of its models: its fragment
    // shader is long (windows, rooms, lifts), and the neon tubes, panes and
    // plain brass beside them need little of it. Its instances neither
    // animate nor stand on the seabed (`pipeline_slot`).
    let city = [None, Some(wgpu::Face::Back)]
        .into_iter()
        .flat_map(|cull| (0..mesh::city::PARTS).map(move |part| (cull, part)))
        .map(|(cull, part)| {
            let label = if cull.is_some() {
                "Dive3d sealed models"
            } else {
                "Dive3d models"
            };
            pipeline(
                &format!("{label} city part{part}"),
                "vs_model",
                "fs_model",
                &model_buffers,
                None,
                true,
                nearer,
                false,
                true,
                &[
                    ("FADING", 0.0),
                    ("FADE_OPAQUE", 1.0),
                    ("MATERIAL", f64::from(world::material::CITY as i32)),
                    ("GROUNDED", 0.0),
                    ("ANIM", 0.0),
                    ("CITY_PART", part as f64),
                ],
                cull,
            )
        })
        .collect();
    // Before anything else, the corners outside the round window are
    // marked as nearest of all, so nothing drawn there is shaded. Its test
    // is `GreaterEqual`, which passes everywhere over the cleared depth just
    // as `Always` would: a depth-writing `Always` turns the V3D's early-Z off
    // for the whole pass, and with it on, hidden quads are dropped at the
    // rasteriser (0.9-2.6 ms a frame on the Pi 5's GL driver).
    let mask = Labelled {
        label: "Dive3d corners".into(),
        pipeline: device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Dive3d corners"),
            layout: Some(pipeline_layout),
            vertex: wgpu::VertexState {
                module: shader,
                entry_point: Some("vs_mask"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: shader,
                entry_point: Some("fs_mask"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: colour,
                    blend: None,
                    write_mask: wgpu::ColorWrites::empty(),
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::GreaterEqual),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: SAMPLES,
                ..Default::default()
            },
            multiview_mask: None,
            cache: gpu.pipeline_cache(),
        }),
    };
    // One sample has no alpha-to-coverage: blending the coverage over the
    // water is the dissolve. Multisampled, the coverage itself does it.
    //
    // Only the ice sheet works its coverage out per pixel; every other
    // fading model has one coverage for the whole instance. Those are
    // compiled without the discard (the CPU drops instances the shader
    // would discard) so the GPU can reject what the opaque pass already
    // hides before it shades it; the ice keeps the discard it needs.
    let fading = {
        let mut pipelines = Vec::with_capacity(MATERIALS.len() * 2 * ANIMS.len());
        for &material in &MATERIALS {
            for grounded in [0.0, 1.0] {
                for &anim in &ANIMS {
                    let ice = material == world::material::ICE as i32;
                    if !ice || grounded > 0.5 {
                        pipelines.push(None);
                        continue;
                    }
                    pipelines.push(Some(pipeline(
                        &model_label("Dive3d fading models", material, grounded, anim),
                        "vs_model",
                        "fs_model",
                        &model_buffers,
                        (!MULTISAMPLED).then_some(blend),
                        !MULTISAMPLED,
                        nearer,
                        true,
                        false,
                        &[
                            ("FADING", 1.0),
                            ("MATERIAL", f64::from(material)),
                            ("GROUNDED", grounded),
                            ("ANIM", f64::from(anim)),
                        ],
                        None,
                    )));
                }
            }
        }
        pipelines
    };
    // And the salon's, last (`glass_slot`).
    let glass = GLASS
        .iter()
        .map(|&(material, anim)| (material, anim, false))
        .chain([(0, 0, true)])
        .map(|(material, anim, salon)| {
            pipeline(
                &format!(
                    "Dive3d glass material{material} anim{anim}{}",
                    if salon { " salon" } else { "" }
                ),
                "vs_model",
                "fs_glass",
                &model_buffers,
                Some(additive),
                false,
                nearer,
                false,
                true,
                &[
                    ("MATERIAL", f64::from(material)),
                    ("ANIM", f64::from(anim)),
                    ("SALON", f64::from(u8::from(salon))),
                ],
                None,
            )
        })
        .collect();
    let sprites = pipeline(
        "Dive3d sprites",
        "vs_sprite",
        "fs_sprite",
        &sprite_buffers,
        Some(additive),
        false,
        nearer,
        false,
        true,
        &[],
        None,
    );
    // Multiplied into what is drawn: the floor darkens under the shadow,
    // and the alpha the sea is handed over with is left alone.
    let multiply = wgpu::BlendState {
        color: wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::Zero,
            dst_factor: wgpu::BlendFactor::Src,
            operation: wgpu::BlendOperation::Add,
        },
        alpha: wgpu::BlendComponent::OVER,
    };
    let shadows = pipeline(
        "Dive3d shadows",
        "vs_shadow",
        "fs_shadow",
        &sprite_buffers,
        Some(multiply),
        false,
        nearer,
        false,
        false,
        &[],
        None,
    );
    // Light that adds in proportion to what is lit: dst * (1 + src), exact
    // on the eight-bit target where a multiply by more than one would clamp.
    let brighten = wgpu::BlendState {
        color: wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::Dst,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Add,
        },
        alpha: wgpu::BlendComponent::OVER,
    };
    let pools = pipeline(
        "Dive3d pools",
        "vs_pool",
        "fs_pool",
        &sprite_buffers,
        Some(brighten),
        false,
        nearer,
        false,
        false,
        &[],
        None,
    );
    let shafts = pipeline(
        "Dive3d shafts",
        "vs_shaft",
        "fs_shaft",
        &sprite_buffers,
        Some(additive),
        false,
        nearer,
        false,
        true,
        &[],
        None,
    );
    let beams = pipeline(
        "Dive3d beams",
        "vs_beam",
        "fs_beam",
        &sprite_buffers,
        Some(additive),
        false,
        nearer,
        false,
        true,
        &[],
        None,
    );
    let plumes = pipeline(
        "Dive3d plumes",
        "vs_plume",
        "fs_plume",
        &sprite_buffers,
        Some(additive),
        false,
        nearer,
        false,
        true,
        &[],
        None,
    );
    // Opaque and writing depth, like the models: the discard is what
    // shapes it, and it is drawn after them so they hide it first.
    let impostors = FORMS
        .iter()
        .map(|&form| {
            pipeline(
                "Dive3d impostors",
                "vs_impostor",
                "fs_impostor",
                &sprite_buffers,
                None,
                true,
                nearer,
                false,
                false,
                &[("FORM", f64::from(form))],
                None,
            )
        })
        .collect();
    // Each probe draws what its pipeline does, with the same depth test,
    // but shades nothing, discards nothing and leaves the colour as it was.
    let keep = wgpu::BlendState {
        color: wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::Zero,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Add,
        },
        alpha: wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::Zero,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Add,
        },
    };
    let probe =
        |vs, fs, buffers: &[Option<wgpu::VertexBufferLayout>], constants: &[(&str, f64)]| {
            pipeline(
                "\0probe",
                vs,
                fs,
                buffers,
                Some(keep),
                false,
                nearer,
                false,
                true,
                constants,
                None,
            )
        };
    let probes = crate::gpu::counting().then(|| Probes {
        fading: fading
            .iter()
            .enumerate()
            .map(|(slot, p)| {
                p.as_ref().map(|_| {
                    // Laid out as the pipelines are: material, grounded, anim.
                    let material = MATERIALS[slot_material(slot)];
                    let grounded = ((slot / ANIMS.len()) % 2) as f64;
                    let anim = ANIMS[slot % ANIMS.len()];
                    probe(
                        "vs_model",
                        "fs_probe_lit",
                        &model_buffers,
                        &[
                            ("MATERIAL", f64::from(material)),
                            ("GROUNDED", grounded),
                            ("ANIM", f64::from(anim)),
                        ],
                    )
                })
            })
            .collect(),
        sprites: probe("vs_sprite", "fs_probe_sprite", &sprite_buffers, &[]),
        impostors: FORMS
            .iter()
            .map(|&form| {
                probe(
                    "vs_impostor",
                    "fs_probe_impostor",
                    &sprite_buffers,
                    &[("FORM", f64::from(form))],
                )
            })
            .collect(),
    });
    Pipelines {
        backgrounds,
        background_cheap,
        background_shimmer,
        terrain,
        models,
        sealed,
        city,
        mask,
        fading,
        glass,
        sprites,
        shadows,
        pools,
        shafts,
        beams,
        plumes,
        impostors,
        probes,
    }
}

impl Nautilus {
    pub(crate) fn new(gpu: &Graphics) -> Result<Self> {
        Self::build(gpu, false)
    }

    /// The scene with every surface a flat grey, to see what texturing costs.
    #[cfg(test)]
    fn with_plain_textures(gpu: &Graphics) -> Result<Self> {
        Self::build(gpu, true)
    }

    fn build(gpu: &Graphics, plain: bool) -> Result<Self> {
        let colour = COLOUR;
        let device = &gpu.device;
        // Tests build many scenes; the library is the same for all of them.
        #[cfg(test)]
        let library = Library::shared();
        #[cfg(not(test))]
        let library = &Library::build();
        let buffer = |label, contents: &[u8], usage| {
            let b = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: contents.len().max(4) as u64,
                usage: usage | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            gpu.queue.write_buffer(&b, 0, contents);
            b
        };
        let vertices = buffer(
            "Dive3d vertices",
            bytemuck::cast_slice(&library.vertices),
            wgpu::BufferUsages::VERTEX,
        );
        let indices = buffer(
            "Dive3d indices",
            bytemuck::cast_slice(&library.indices),
            wgpu::BufferUsages::INDEX,
        );
        let ground = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Dive3d seabed"),
            size: (terrain::SLOTS * terrain::VERTICES * std::mem::size_of::<terrain::Point>())
                as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let ground_index = terrain::indices();
        let ground_indices = buffer(
            "Dive3d seabed indices",
            bytemuck::cast_slice(&ground_index),
            wgpu::BufferUsages::INDEX,
        );
        let instances = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Dive3d instances"),
            size: (MAX_INSTANCES * std::mem::size_of::<Instance>()) as u64,
            // Read by `cs_pose`, whose output is what is drawn.
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let sprite_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Dive3d sprites"),
            size: (MAX_SPRITES * std::mem::size_of::<Sprite>()) as u64,
            // Read by `cs_sprites` too.
            usage: wgpu::BufferUsages::VERTEX
                | wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let tunnel = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Dive3d tunnel"),
            size: (MAX_TUNNEL_VERTICES * std::mem::size_of::<Vertex>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let tunnel_indices = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Dive3d tunnel indices"),
            size: (MAX_TUNNEL_INDICES * 4) as u64,
            usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let globals = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Dive3d globals"),
            size: std::mem::size_of::<Globals>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Dive3d globals"),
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
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 5,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 12,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 13,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 14,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 15,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 16,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 17,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 19,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        // The surfaces, painted once.
        let ice_bake = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Dive3d ice bake"),
            size: wgpu::Extent3d {
                width: ICE_BAKE_RES,
                height: ICE_BAKE_RES,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let painted = textures::paint_all();
        let surfaces = surface_array(
            device,
            &gpu.queue,
            "Dive3d surfaces",
            textures::SIZE,
            &painted.surfaces,
        );
        let fine = surface_array(
            device,
            &gpu.queue,
            "Dive3d fine surfaces",
            textures::FINE_SIZE,
            &painted.fine,
        );
        let normals = surface_array(
            device,
            &gpu.queue,
            "Dive3d fine normals",
            textures::FINE_SIZE,
            &painted.normals,
        );
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("Dive3d surfaces"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            // No anisotropic filtering: it measured 0.50 ms on the Pi and
            // changed no preview pixel, because the surface samples carry
            // their level of detail explicitly.
            anisotropy_clamp: 1,
            ..Default::default()
        });
        let ice_bake_view = ice_bake.create_view(&wgpu::TextureViewDescriptor::default());
        let array = wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        };
        let surfaces_view = surfaces.create_view(&array);
        let fine_view = fine.create_view(&array);
        let normals_view = normals.create_view(&array);
        let caustic = caustic_texture(device, &gpu.queue);
        let caustic_view = caustic.create_view(&wgpu::TextureViewDescriptor::default());
        let ripples = ripple_texture(device, &gpu.queue);
        let ripples_view = ripples.create_view(&wgpu::TextureViewDescriptor::default());
        let caustic_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("Dive3d caustics"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Dive3d shader"),
            source: wgpu::ShaderSource::Wgsl(scene_shader()),
        });
        let floor_light = FloorLight::new(device, &shader, &layout, &globals);
        let bindings = Bindings {
            layout: layout.clone(),
            globals: globals.clone(),
            surfaces: surfaces_view,
            fine: fine_view,
            normals: normals_view,
            sampler,
            caustic: caustic_view,
            ripples: ripples_view,
            caustic_sampler,
            ice_bake: ice_bake_view,
            light_map: floor_light.light_view.clone(),
            model_light_map: floor_light.model_view.clone(),
        };
        let stream = stream::Stream::new(gpu);
        let group = bindings.group(device, &stream.view);

        let render = render_size();
        let target = |label, format, samples, usage| {
            target_view(device, label, render, format, samples, usage)
        };
        let sea_texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Dive3d sea"),
            size: wgpu::Extent3d {
                width: render,
                height: render,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: colour,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let sea = sea_texture.create_view(&wgpu::TextureViewDescriptor::default());
        // Without multisampling the sea is drawn straight into the texture the
        // Slint samples; with it, into a multisampled target that resolves
        // into `sea`.
        let colour_target = if MULTISAMPLED {
            target(
                "Dive3d colour",
                colour,
                SAMPLES,
                wgpu::TextureUsages::RENDER_ATTACHMENT,
            )
        } else {
            sea.clone()
        };
        let depth = target(
            "Dive3d depth",
            DEPTH,
            SAMPLES,
            wgpu::TextureUsages::RENDER_ATTACHMENT,
        );
        let resolved = sea;

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Dive3d pipeline layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let sprite_compute = PerItem::new(
            device,
            &shader,
            &globals,
            &sprite_buffer,
            "Dive3d sprites drawn",
            "cs_sprites",
        );
        let posed = PerItem::new(
            device,
            &shader,
            &globals,
            &instances,
            "Dive3d instances posed",
            "cs_pose",
        );
        let underwater = std::env::var_os("SPOTIFY_ROUND_UNDERWATER").is_some();
        let lowpoly = std::env::var_os("SPOTIFY_ROUND_LOWPOLY").is_some();
        let switches = look_switches(underwater, lowpoly);
        let Pipelines {
            backgrounds,
            background_cheap,
            background_shimmer,
            terrain,
            models,
            sealed,
            city,
            mask,
            fading,
            glass,
            sprites,
            shadows,
            pools,
            shafts,
            beams,
            plumes,
            impostors,
            probes,
        } = compile(gpu, &shader, &pipeline_layout, colour, plain, switches);

        let levels = std::env::var("DIVE3D_TERRAIN_LEVELS")
            .ok()
            .and_then(|v| v.trim().parse::<usize>().ok())
            .unwrap_or(3);
        let terrain_state = Terrain::with_levels(levels);
        tracing::info!(
            models = library.lods.len(),
            vertices = library.vertices.len(),
            levels = levels,
            "3D dive ready"
        );
        Ok(Self {
            shader,
            pipeline_layout,
            colour_format: colour,
            plain,
            switches,
            backgrounds,
            background_cheap,
            background_shimmer,
            terrain_pipeline: terrain,
            models,
            sealed,
            city,
            mask,
            fading,
            glass,
            sprites,
            shadows,
            pools,
            shafts,
            beams,
            plumes,
            impostors,
            probes,
            globals,
            group,
            bindings,
            stream,
            vertices,
            indices,
            lods: library.lods.clone(),
            closed: library.sealed.clone(),
            reach: library.reach.clone(),
            ground,
            ground_indices,
            ground_count: ground_index.len() as u32,
            terrain: terrain_state,
            tunnel,
            tunnel_indices,
            tunnel_uploaded: None,
            instances,
            order: Vec::new(),
            staged: Vec::new(),
            draws: Vec::new(),
            sprite_compute,
            posed,
            floor_light,
            sprite_buffer,
            colour: colour_target,
            sea_texture,
            render,
            depth,
            resolved,
            static_cache: StaticCache::default(),
            ice_bake,
            ice_origin: [0.0; 2],
            ice_centre: None,
            ice_visit: None,
            voyage: Voyage::default(),
            helm: Helm::default(),
            seabed: std::sync::Arc::new(Seabed::blank()),
            visit: None,
            underwater,
            lowpoly,
            frame: Frame::new(),
            seconds: 0.0,
            pose: None,
            #[cfg(test)]
            skip: 0,
            #[cfg(test)]
            skip_effects: 0,
            #[cfg(test)]
            skip_elements: 0,
        })
    }

    /// Compile every pipeline again with `switches`.
    fn recompile(&mut self, gpu: &Graphics, switches: u32) {
        let p = compile(
            gpu,
            &self.shader,
            &self.pipeline_layout,
            self.colour_format,
            self.plain,
            switches,
        );
        self.backgrounds = p.backgrounds;
        self.background_cheap = p.background_cheap;
        self.background_shimmer = p.background_shimmer;
        self.terrain_pipeline = p.terrain;
        self.models = p.models;
        self.sealed = p.sealed;
        self.city = p.city;
        self.mask = p.mask;
        self.fading = p.fading;
        self.glass = p.glass;
        self.sprites = p.sprites;
        self.shadows = p.shadows;
        self.pools = p.pools;
        self.shafts = p.shafts;
        self.beams = p.beams;
        self.plumes = p.plumes;
        self.impostors = p.impostors;
        self.probes = p.probes;
        self.switches = switches;
    }

    /// A dive leaving out what `DIVE3D_SKIP` says, a decimal mask ([`part`]).
    #[cfg(test)]
    pub(crate) fn skipping(gpu: &Graphics) -> Result<Self> {
        let mut scene = Self::new(gpu)?;
        scene.skip = std::env::var("DIVE3D_SKIP")
            .ok()
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(0);
        Ok(scene)
    }

    /// Whether a benchmark asked to leave `part` out. Never, outside the tests.
    #[cfg(test)]
    fn skips(&self, part: u64) -> bool {
        self.skip & part != 0
    }

    #[cfg(not(test))]
    fn skips(&self, _part: u64) -> bool {
        false
    }

    fn draw(&mut self, gpu: &Graphics, seconds: f64, visit: u64, _frame: usize) -> Result<()> {
        #[cfg(test)]
        let clock = std::time::Instant::now();
        // The frame's phases, for Tracy (`profiling`); the same as the
        // timings `DIVE3D_PHASES` prints from the tests.
        let mut phase = crate::profiling::Phase::new(tracing::trace_span!("dive3d build"));
        let seed = seed_of(visit);
        if self.visit != Some(visit) {
            // A new visit: a new seabed, and the boat settles onto it afresh.
            self.seabed = std::sync::Arc::new(Seabed::new(visit, seed));
            // Its still scenery placed ahead on a thread of its own; the
            // tests' frames place it in step, the same whatever the timing.
            self.static_cache = if cfg!(test) {
                StaticCache::default()
            } else {
                // This thread builds the frames, and leaves the seabed's
                // baking to the scenery's.
                world::leave_baking();
                StaticCache::background(self.seabed.clone())
            };
            self.helm = Helm::default();
            self.terrain.clear();
            self.frame.forget_tunnel();
            self.visit = Some(visit);
        }
        let voyage = self.voyage.advance(seconds, seed);
        let pose = self.helm.steer(&self.seabed, voyage, seconds);
        self.seconds = seconds;
        self.pose = Some(pose);
        // Behind the salon's shutters nothing outside it is built, streamed
        // or drawn: no seabed, tunnel, ice or open water (`world::build`
        // places the salon alone).
        let outside = !pose.blind();
        let t = seconds.rem_euclid(6_000.0) as f32;
        let world = World {
            seabed: &self.seabed,
            pose,
            t,
            slack: 0.0,
        };
        world::NO_SIGHT_CULL.store(
            self.skips(part::NO_SIGHT_CULL),
            std::sync::atomic::Ordering::Relaxed,
        );
        #[cfg(test)]
        world::SKIPPED.store(self.skip, std::sync::atomic::Ordering::Relaxed);
        world::build(&world, &mut self.frame, &mut self.static_cache);
        // The museum's models and paintings, a piece a frame as it nears,
        // let go once it is behind.
        let wanted = world::museum_ahead(&self.seabed, pose.pos[0]);
        #[cfg_attr(not(test), allow(unused_mut))]
        let mut regroup = self.stream.step(gpu, &mut self.lods, wanted);
        // A screenshot jumps straight to its moment: there it all comes in
        // at once (`stream_comes_and_goes` steps it a piece at a time).
        #[cfg(test)]
        while wanted && !self.stream.complete() {
            regroup |= self.stream.step(gpu, &mut self.lods, wanted);
        }
        if regroup {
            self.group = self.bindings.group(&gpu.device, &self.stream.view);
        }
        // Bake the ice sheet's noise for the region around the camera, and
        // re-bake only when the camera has moved far enough that the margin
        // is gone (16 of the 64 units).
        let camera = [pose.pos[0], pose.pos[2]];
        let stale = outside && self.ice_visit != Some(visit)
            || match self.ice_centre {
                None => true,
                Some(c) => (camera[0] - c[0]).hypot(camera[1] - c[1]) > 16.0,
            };
        if stale {
            let origin = [camera[0] - ICE_BAKE_HALF, camera[1] - ICE_BAKE_HALF];
            let data = world::ice_bake(&world, origin, ICE_BAKE_SIZE, ICE_BAKE_RES);
            // Frames still being submitted use it.
            gpu.write_texture(
                &self.ice_bake,
                0,
                wgpu::Origin3d::ZERO,
                data,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(ICE_BAKE_RES * 4),
                    rows_per_image: Some(ICE_BAKE_RES),
                },
                wgpu::Extent3d {
                    width: ICE_BAKE_RES,
                    height: ICE_BAKE_RES,
                    depth_or_array_layers: 1,
                },
            );
            self.ice_origin = origin;
            self.ice_centre = Some(camera);
            self.ice_visit = Some(visit);
        }
        #[cfg(test)]
        let build_done = clock.elapsed();
        phase.next(tracing::trace_span!("dive3d terrain"));
        self.terrain.set_coarse(self.skips(part::COARSE_SEABED));
        let ground = &self.ground;
        let mut rebuilt = false;
        // From the salon, only what shows between the shutters.
        let shows = if self.skips(part::WHOLE_SEA) {
            Some(world::salon::WHOLE_VIEW)
        } else {
            world::salon::sea_shows(&pose)
        };
        let through = Through::new(&pose, shows);
        let around = if outside {
            self.terrain.update(&world, |slot, points| {
                let at = slot as usize * terrain::VERTICES * std::mem::size_of::<terrain::Point>();
                gpu.queue
                    .write_buffer(ground, at as u64, bytemuck::cast_slice(points));
                rebuilt = true;
            })
        } else {
            Vec::new()
        };
        // Those drawn; the light map takes them all, as what stands on a tile
        // out of view may itself be in it.
        let mut tiles = around.clone();
        if !through.whole() {
            self.terrain.seen(&mut tiles, |p, r| through.sees(p, r));
        }
        let tiles = tiles;
        #[cfg(test)]
        let terrain_done = clock.elapsed();
        phase.next(tracing::trace_span!("dive3d order"));
        let tunnel_first = self.skips(part::TUNNEL_FIRST);
        // Along its axis the tunnel's lower walls lie under the cave's own
        // floor, so drawn first they are shaded and then covered: the tunnel
        // goes after the seabed there (1.1-1.5 ms in the cave and at the
        // brine's end, where the boat looks along it). Off the axis, at a mouth, the
        // walls are what hides the seabed behind them and go first.
        let tunnel_late = !tunnel_first
            && world
                .seabed
                .tunnel_at(world.pose.pos[0])
                .is_some_and(|(c, _, _)| {
                    (world.pose.pos[1] - c[1]).hypot(world.pose.pos[2] - c[2]) < world::TUNNEL * 0.7
                });
        // The seabed's light map, drawn only while a light reaches the
        // seabed and any of the sea shows: with none, `vs_terrain` reads nothing and the map's
        // passes are left out. Without it the models take every light
        // through their loop (`Frame::model_lights`).
        let middle = FloorLight::middle(world.pose.pos);
        let floor_lights = if self.skips(part::LIGHTS) {
            0
        } else {
            self.floor_light
                .upload(&gpu.queue, middle, &self.frame.lights)
        };
        let light_map = floor_lights > 0
            && !around.is_empty()
            && through.shows.is_some()
            && !self.skips(part::SEA)
            && !self.skips(part::TERRAIN);
        let mut uniforms = globals(&world, &self.frame, light_map);
        if self.skips(part::LIGHTS) {
            uniforms.counts[0] = 0.0;
        }
        uniforms.ice = [
            self.ice_origin[0],
            self.ice_origin[1],
            1.0 / ICE_BAKE_SIZE,
            0.0,
        ];
        if rebuilt {
            self.floor_light.rebuilt();
        }
        let redraw_floor = light_map && {
            let under = self.terrain.within(&around, middle, FLOOR_MAP_HALF);
            self.floor_light.floor(middle, under)
        };
        if !light_map {
            uniforms.floor_map[2] = 0.0;
        }
        let mut switches = look_switches(self.underwater, self.lowpoly);
        if self.skips(part::NO_NOISE) {
            switches |= shader_switch::NO_NOISE;
        }
        if self.skips(part::CHEAP_MODELS) {
            switches |= shader_switch::CHEAP_MODELS;
        }
        if self.skips(part::CHEAP_TERRAIN) {
            switches |= shader_switch::CHEAP_TERRAIN;
        }
        if self.skips(part::CHEAP_BACKGROUND) {
            switches |= shader_switch::CHEAP_BACKGROUND;
        }
        if self.skips(part::UNDERWATER_GRADE) {
            switches |= shader_switch::UNDERWATER_GRADE;
        }
        if self.skips(part::TERRAIN_FACETS) {
            switches |= shader_switch::TERRAIN_FACETS;
        }
        if self.skips(part::SEDIMENT) {
            switches |= shader_switch::NO_SEDIMENT;
        }
        // Only a benchmark changes them, and it pays for the compile.
        if switches != self.switches {
            self.recompile(gpu, switches);
        }
        let sky = sky_mode(&uniforms);
        gpu.queue
            .write_buffer(&self.globals, 0, bytemuck::bytes_of(&uniforms));

        // The solid instances that are fully there, those fading in or out
        // (the ice always, as it fades by where it is), then the translucent
        // ones; each material's together, so its pipeline is bound once. The
        // solid ones go nearest first, within each draw and draw by draw, so
        // the depth test turns away what lies behind them before it is
        // shaded. The translucent ones keep the order they were placed in:
        // they add up, and in ten bits a channel even the order of adding
        // can show.
        let fades = |i: &Instance| i.extra[2] < 0.999 || ice_sheet(i);
        // A mirrored instance turns its model inside out.
        let mirrored = |i: &Instance| {
            let [a, b, c] = i.rows.map(|r| [r[0], r[1], r[2]]);
            let det = a[0] * (b[1] * c[2] - b[2] * c[1]) - a[1] * (b[0] * c[2] - b[2] * c[0])
                + a[2] * (b[0] * c[1] - b[1] * c[0]);
            det < 0.0
        };
        let closed = &self.closed;
        let kind_of = |model: usize, i: &Instance| {
            // Only the ice keeps the blended path: its coverage is per pixel.
            // Every other fading instance is drawn with the solid pipelines
            // and fades its colour into the water, so it keeps its depth and
            // costs no blend.
            if fades(i) && ice_sheet(i) {
                Kind::Fading
            } else if closed[model] && !mirrored(i) {
                Kind::Sealed
            } else {
                Kind::Solid
            }
        };
        let lods = &self.lods;
        let sea = self.render as f32;
        let haze = uniforms.water[3];
        let full = self.skips(part::FULL_DETAIL);
        let coarse = self.skips(part::COARSE_DETAIL);
        let level_of = |model: usize, i: &Instance| {
            if full {
                0
            } else if coarse {
                lods[model].len() - 1
            } else {
                // The kelp is the one model whose coarse LOD holds up at
                // distance: bias its LOD choice so the far half uses it. The
                // branching corals' coarser levels change only the shading
                // across branches a few pixels wide, not along the long thin
                // triangles their edge measure sees, so they go coarser too,
                // as do the anemones' tentacles and the sea whips.
                let bias = if model == mesh::Model::Kelp as usize {
                    2.0
                } else if model == mesh::Model::Coral as usize
                    || model == mesh::Model::CoralFinger as usize
                    || model == mesh::Model::CoralBush as usize
                    || model == mesh::Model::Anemone as usize
                    || model == mesh::Model::SeaWhip as usize
                {
                    4.0
                } else if model == mesh::Model::Tree as usize {
                    // The forest's trees are dark shapes in thick water: a
                    // coarser crown's shading and outline do not show until
                    // well inside the haze, and a wood seen down its length
                    // is a few hundred of them.
                    12.0
                } else if model == mesh::Model::CoralBrain as usize {
                    // A boulder coral's grooves are its texture's; its
                    // coarser domes lose only a little roundness at the rim.
                    2.0
                } else {
                    1.0
                };
                level_of(&lods[model], i, &pose, sea, haze, bias)
            }
        };
        let out = pose.basis[2];
        let depth = |i: &Instance| {
            (0..3)
                .map(|r| (i.rows[r][3] - pose.pos[r]) * out[r])
                .sum::<f32>()
        };
        // A benchmark may hide a whole model group before it is staged, so
        // sorting and uploading skip it too; in production this is always 0.
        #[cfg(test)]
        let hides = self.skip_effects;
        #[cfg(not(test))]
        let hides = 0u64;
        let depth_first = self.skips(part::DEPTH_FIRST_DRAWS);
        let salon_first = !self.skips(part::WHOLE_SEA);
        // The scenery elements a benchmark leaves out (`world::element`).
        #[cfg(test)]
        let elements = self.skip_elements
            | if self.skips(part::DEBRIS) {
                1 << world::element::DEBRIS
            } else {
                0
            };
        #[cfg(not(test))]
        let elements = 0u64;
        let shown = |i: &Instance| elements == 0 || elements & (1 << world::element_of(i)) == 0;
        let reach = &self.reach;
        // In the salon only what is in view of it, and of the sea what shows
        // through its windows.
        let through = &through;
        let view = Through::new(&pose, Some(world::salon::WHOLE_VIEW));
        let in_sight = |model: usize, i: &Instance| {
            if !pose.indoors || through.whole() {
                return true;
            }
            // Room for what a thing does: its stroke or its sway. A medusa
            // rises on hers, past any reach of its own.
            let room = match i.anim[0] {
                0.0 => 1.01,
                a if a == world::anim::SWAY => 1.5,
                a if a == world::anim::PULSE || a == world::anim::TRAIL => return true,
                _ => 2.5,
            };
            let axes = (0..3)
                .map(|c| (0..3).map(|r| i.rows[r][c] * i.rows[r][c]).sum::<f32>())
                .fold(0.0f32, f32::max)
                .sqrt();
            let by = if in_salon(i) { &view } else { through };
            by.sees(i.rows.map(|r| r[3]), axes * reach[model] * room)
        };
        let order = &mut self.order;
        order.clear();
        for (model, list) in self.frame.solid.iter().enumerate() {
            order.extend(
                list.iter()
                    .enumerate()
                    .filter(|_| !hides_model(hides, model) && lods[model][0].count > 0)
                    .filter(|(_, i)| shown(i) && in_sight(model, i))
                    // The ice's coverage is per pixel; every other fading
                    // instance at zero coverage would discard every fragment,
                    // so it is not drawn at all.
                    .filter(|(_, i)| i.extra[2] > 0.01 || ice_sheet(i))
                    .map(|(index, i)| Staged {
                        kind: kind_of(model, i),
                        slot: staged_slot(i, depth(i)) as u32,
                        model: model as u32,
                        lod: level_of(model, i) as u32,
                        depth: depth(i),
                        index: index as u32,
                    }),
            );
        }
        // Glass has a pipeline for each material and animation.
        for (model, list) in self.frame.glass.iter().enumerate() {
            order.extend(
                list.iter()
                    .enumerate()
                    .filter(|_| !hides_model(hides, model) && lods[model][0].count > 0)
                    .filter(|(_, i)| shown(i) && in_sight(model, i))
                    .map(|(index, i)| Staged {
                        kind: Kind::Glass,
                        slot: glass_slot(i) as u32,
                        model: model as u32,
                        lod: level_of(model, i) as u32,
                        depth: 0.0,
                        index: index as u32,
                    }),
            );
        }
        #[cfg(test)]
        let order_done = clock.elapsed();
        phase.next(tracing::trace_span!("dive3d sort"));
        // The cap is honest: drop the overflow before sorting and staging, so
        // the work above it is not paid for and then thrown away.
        order.truncate(MAX_INSTANCES);
        order.sort_unstable_by(|a, b| {
            let kind = a.kind.cmp(&b.kind);
            if kind != std::cmp::Ordering::Equal {
                return kind;
            }
            // Fading models blend back to front, so the farthest goes first;
            // solid models go nearest first so the depth test can reject what
            // lies behind them.
            if a.kind == Kind::Fading {
                b.depth
                    .total_cmp(&a.depth)
                    .then(a.slot.cmp(&b.slot))
                    .then(a.model.cmp(&b.model))
                    .then(a.lod.cmp(&b.lod))
                    .then(a.index.cmp(&b.index))
            } else {
                a.slot
                    .cmp(&b.slot)
                    .then(a.model.cmp(&b.model))
                    .then(a.lod.cmp(&b.lod))
                    .then(a.depth.total_cmp(&b.depth))
                    .then(a.index.cmp(&b.index))
            }
        });
        #[cfg(test)]
        let sort_done = clock.elapsed();
        phase.next(tracing::trace_span!("dive3d stage"));
        let all = &mut self.staged;
        let draws = &mut self.draws;
        all.clear();
        draws.clear();
        for s in order.iter().take(MAX_INSTANCES) {
            let lists = if s.kind == Kind::Glass {
                &self.frame.glass
            } else {
                &self.frame.solid
            };
            all.push(lists[s.model as usize][s.index as usize]);
            let (slot, model, lod) = (s.slot as usize, s.model as usize, s.lod as usize);
            match draws.last_mut() {
                Some(d) if (d.kind, d.slot, d.model, d.lod) == (s.kind, slot, model, lod) => {
                    d.count += 1
                }
                _ => draws.push(Draw {
                    kind: s.kind,
                    slot,
                    model,
                    lod,
                    first: all.len() as u32 - 1,
                    count: 1,
                    nearest: s.depth,
                }),
            }
        }
        // Stable, so the translucent draws stay in the order they came.
        draws.sort_by(|a, b| {
            // The salon's before the sea's, which its walls hide.
            let indoors = |d: &Draw| salon_first && d.indoors();
            let kind = a.kind.cmp(&b.kind).then(indoors(b).cmp(&indoors(a)));
            if kind != std::cmp::Ordering::Equal {
                return kind;
            }
            match a.kind {
                // The instances are already back to front; keep them so.
                Kind::Fading => b.nearest.total_cmp(&a.nearest),
                Kind::Glass => std::cmp::Ordering::Equal,
                // Material-major binds each pipeline once; nearest-first lets
                // the depth test reject more fragments before shading them.
                _ if depth_first => a
                    .nearest
                    .total_cmp(&b.nearest)
                    .then(a.slot.cmp(&b.slot))
                    .then(a.model.cmp(&b.model))
                    .then(a.lod.cmp(&b.lod)),
                _ => a.slot.cmp(&b.slot).then(a.nearest.total_cmp(&b.nearest)),
            }
        });
        #[cfg(test)]
        let stage_done = clock.elapsed();
        phase.next(tracing::trace_span!("dive3d upload"));
        // The tunnel is in world space already: one instance that moves nothing.
        let tunnel_count = self.frame.tunnel_indices.len().min(MAX_TUNNEL_INDICES) as u32;
        let tunnel_fits =
            outside && tunnel_count > 0 && self.frame.tunnel.len() <= MAX_TUNNEL_VERTICES;
        let tunnel_drawn = tunnel_fits && all.len() < MAX_INSTANCES;
        let tunnel_instance = all.len() as u32;
        if tunnel_drawn {
            all.push(Instance {
                rows: [
                    [1.0, 0.0, 0.0, 0.0],
                    [0.0, 1.0, 0.0, 0.0],
                    [0.0, 0.0, 1.0, 0.0],
                ],
                colour: [0.15, 0.13, 0.12, 0.0],
                anim: [0.0; 4],
                extra: [world::material::VAULT, 0.0, 1.0, 0.0],
                surface: [textures::Surface::Vault.layer(), 1.5, 0.0, 0.0],
                floor: [0.0; 4],
            });
        }
        // It is only rebuilt when the boat has moved on by a ring of it.
        if tunnel_fits && self.tunnel_uploaded != Some(self.frame.tunnel_version) {
            let packed: Vec<mesh::Packed> =
                self.frame.tunnel.iter().map(mesh::Packed::from).collect();
            gpu.queue
                .write_buffer(&self.tunnel, 0, bytemuck::cast_slice(&packed));
            gpu.queue.write_buffer(
                &self.tunnel_indices,
                0,
                bytemuck::cast_slice(&self.frame.tunnel_indices[..tunnel_count as usize]),
            );
            self.tunnel_uploaded = Some(self.frame.tunnel_version);
        }
        // A benchmark may filter whole sprite kinds out; production takes the
        // frame's list as it is. The filtered list is a local so the rest of
        // the draw keeps borrowing `self` immutably.
        #[cfg(test)]
        let filtered_sprites: Vec<Sprite>;
        #[cfg(test)]
        let sprites: &[Sprite] = {
            let limit = self.frame.sprites.len().min(MAX_SPRITES);
            let hidden = self.skip_effects & effect::SPRITE_BITS;
            if hidden == 0 {
                &self.frame.sprites[..limit]
            } else {
                filtered_sprites = self.frame.sprites[..limit]
                    .iter()
                    .copied()
                    .filter(|s| hidden & sprite_bit(s.tint[3]) == 0)
                    .collect();
                &filtered_sprites
            }
        };
        #[cfg(not(test))]
        let sprites = &self.frame.sprites[..self.frame.sprites.len().min(MAX_SPRITES)];
        let all = &self.staged;
        gpu.queue
            .write_buffer(&self.instances, 0, bytemuck::cast_slice(all));
        // The shafts of sunlight follow the sprites in the same buffer.
        let shafts = &self.frame.shafts[..self.frame.shafts.len().min(MAX_SPRITES - sprites.len())];
        gpu.queue
            .write_buffer(&self.sprite_buffer, 0, bytemuck::cast_slice(sprites));
        gpu.queue.write_buffer(
            &self.sprite_buffer,
            std::mem::size_of_val(sprites) as u64,
            bytemuck::cast_slice(shafts),
        );
        // The searchlight beams follow the shafts.
        let beams = &self.frame.beams[..self
            .frame
            .beams
            .len()
            .min(MAX_SPRITES - sprites.len() - shafts.len())];
        gpu.queue.write_buffer(
            &self.sprite_buffer,
            (std::mem::size_of_val(sprites) + std::mem::size_of_val(shafts)) as u64,
            bytemuck::cast_slice(beams),
        );
        // And the far coral follows the beams, sorted by form, which each
        // has a pipeline of its own.
        self.frame.impostors.sort_by_key(form_slot);
        let impostors = &self.frame.impostors[..self
            .frame
            .impostors
            .len()
            .min(MAX_SPRITES - sprites.len() - shafts.len() - beams.len())];
        gpu.queue.write_buffer(
            &self.sprite_buffer,
            (std::mem::size_of_val(sprites)
                + std::mem::size_of_val(shafts)
                + std::mem::size_of_val(beams)) as u64,
            bytemuck::cast_slice(impostors),
        );
        // The vents' plumes come last.
        let plumes = &self.frame.plumes[..self
            .frame
            .plumes
            .len()
            .min(MAX_SPRITES - sprites.len() - shafts.len() - beams.len() - impostors.len())];
        gpu.queue.write_buffer(
            &self.sprite_buffer,
            (std::mem::size_of_val(sprites)
                + std::mem::size_of_val(shafts)
                + std::mem::size_of_val(beams)
                + std::mem::size_of_val(impostors)) as u64,
            bytemuck::cast_slice(plumes),
        );
        // The contact shadows after them.
        let shadows = &self.frame.shadows[..self.frame.shadows.len().min(
            MAX_SPRITES
                - sprites.len()
                - shafts.len()
                - beams.len()
                - impostors.len()
                - plumes.len(),
        )];
        gpu.queue.write_buffer(
            &self.sprite_buffer,
            (std::mem::size_of_val(sprites)
                + std::mem::size_of_val(shafts)
                + std::mem::size_of_val(beams)
                + std::mem::size_of_val(impostors)
                + std::mem::size_of_val(plumes)) as u64,
            bytemuck::cast_slice(shadows),
        );
        // And the pools of lamplight last.
        let pools = &self.frame.pools[..self.frame.pools.len().min(
            MAX_SPRITES
                - sprites.len()
                - shafts.len()
                - beams.len()
                - impostors.len()
                - plumes.len()
                - shadows.len(),
        )];
        gpu.queue.write_buffer(
            &self.sprite_buffer,
            (std::mem::size_of_val(sprites)
                + std::mem::size_of_val(shafts)
                + std::mem::size_of_val(beams)
                + std::mem::size_of_val(impostors)
                + std::mem::size_of_val(plumes)
                + std::mem::size_of_val(shadows)) as u64,
            bytemuck::cast_slice(pools),
        );

        #[cfg(test)]
        let upload_done = clock.elapsed();
        phase.next(tracing::trace_span!("dive3d encode"));
        if stats() {
            let tris: u64 = draws
                .iter()
                .map(|d| u64::from(lods[d.model][d.lod].count) * u64::from(d.count))
                .sum::<u64>()
                / 3;
            let mut by_lod = [0u64; mesh::LODS];
            for d in draws.iter() {
                by_lod[d.lod] += u64::from(lods[d.model][d.lod].count) / 3 * u64::from(d.count);
            }
            let verts: u64 = draws
                .iter()
                .map(|d| u64::from(lods[d.model][d.lod].vertices) * u64::from(d.count))
                .sum();
            eprintln!(
                "dive3d stats: {} draws, {} instances, {} model tris (lod {:?}), {} model verts, {} terrain tiles, {} sprites",
                draws.len(),
                all.len(),
                tris,
                by_lod,
                verts,
                tiles.len(),
                sprites.len() + shafts.len() + beams.len()
            );
            // Which models pay for the frame, the heaviest first.
            let mut per_model = vec![[0u64; 3]; lods.len()];
            for d in draws.iter() {
                let e = &mut per_model[d.model];
                e[0] += 1;
                e[1] += u64::from(d.count);
                e[2] += u64::from(lods[d.model][d.lod].vertices) * u64::from(d.count);
            }
            let mut top: Vec<_> = per_model.into_iter().enumerate().collect();
            top.sort_by(|a, b| b.1[2].cmp(&a.1[2]));
            let mut line = String::new();
            for (model, [draws, instances, verts]) in top.into_iter().take(10) {
                line += &format!(
                    " {:?}: {draws}d/{instances}i/{verts}v",
                    mesh::Model::ALL[model]
                );
            }
            eprintln!("dive3d models:{line}");
        }

        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("Dive3d encoder"),
            });
        let this = &*self;
        let result = gpu.profiled("Nautilus", &mut encoder, |encoder| -> Result<()> {
            if !sprites.is_empty() && !this.skips(part::SEA) && !this.skips(part::SPRITES) {
                this.sprite_compute.dispatch(encoder, sprites.len() as u32);
            }
            if !this.staged.is_empty() && !this.skips(part::SEA) {
                this.posed.dispatch(encoder, this.staged.len() as u32);
            }
            if light_map {
                this.floor_light.encode(
                    encoder,
                    redraw_floor,
                    &this.group,
                    &this.ground,
                    &this.ground_indices,
                );
            }
            if !this.skips(part::SEA) {
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("Dive3d sea pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: if MULTISAMPLED {
                            &this.colour
                        } else {
                            &this.resolved
                        },
                        depth_slice: None,
                        resolve_target: if MULTISAMPLED {
                            Some(&this.resolved)
                        } else {
                            None
                        },
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            // Multisampled: only the resolved image is needed.
                            store: if MULTISAMPLED {
                                wgpu::StoreOp::Discard
                            } else {
                                wgpu::StoreOp::Store
                            },
                        },
                    })],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &this.depth,
                        depth_ops: Some(wgpu::Operations {
                            load: wgpu::LoadOp::Clear(0.0),
                            store: wgpu::StoreOp::Discard,
                        }),
                        stencil_ops: None,
                    }),
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                pass.set_bind_group(0, &this.group, &[]);
                // Test builds can render the whole pass at a fraction of the
                // panel, to price a resolution the way `DIVE3D_SCALE` asks.
                #[cfg(test)]
                let scale = draw_scale();
                #[cfg(not(test))]
                let scale = 1.0f32;
                let wide = this.render as f32 * scale;
                if scale < 1.0 {
                    pass.set_viewport(0.0, 0.0, wide, wide, 0.0, 1.0);
                }
                if this.skips(part::QUARTER) {
                    let half = this.render as f32 / 2.0;
                    pass.set_viewport(0.0, 0.0, half, half, 0.0, 1.0);
                }

                if !this.skips(part::MASK) {
                    pass.set_pipeline(&this.mask);
                    crate::gpu::counted_draw(
                        &mut pass,
                        &this.mask.label,
                        0,
                        0..MASK_VERTICES,
                        0..1,
                    );
                }
                // What is fully there goes first, so the seabed behind it, and
                // every other model, can be skipped before it is shaded.
                pass.set_vertex_buffer(1, this.posed.drawn.slice(..));
                let draw_terrain = |pass: &mut wgpu::RenderPass| {
                    pass.set_pipeline(&this.terrain_pipeline);
                    draw_tiles(
                        pass,
                        &this.ground,
                        &this.ground_indices,
                        this.ground_count,
                        &tiles,
                        &this.terrain_pipeline.label,
                    );
                };
                if !this.skips(part::TERRAIN) && this.skips(part::TERRAIN_FIRST) {
                    draw_terrain(&mut pass);
                }
                if this.skips(part::QUARTER_MODELS) {
                    let half = this.render as f32 / 2.0;
                    pass.set_viewport(0.0, 0.0, half, half, 0.0, 1.0);
                }
                // What is outside the salon is drawn only where it shows.
                let clip = |pass: &mut wgpu::RenderPass, sea: bool| {
                    if through.whole() {
                        return;
                    }
                    let [x, y, w, h] = if sea {
                        through.pixels(wide)
                    } else {
                        [0, 0, this.render, this.render]
                    };
                    pass.set_scissor_rect(x, y, w, h);
                };
                let draw_tunnel = |pass: &mut wgpu::RenderPass| {
                    if tunnel_drawn && !this.skips(part::MODELS) && !this.skips(part::TUNNEL) {
                        let pipeline = this.models[pipeline_slot(&all[tunnel_instance as usize])]
                            .as_ref()
                            .expect("the tunnel is not the city");
                        pass.set_pipeline(pipeline);
                        pass.set_vertex_buffer(0, this.tunnel.slice(..));
                        pass.set_index_buffer(
                            this.tunnel_indices.slice(..),
                            wgpu::IndexFormat::Uint32,
                        );
                        crate::gpu::counted_draw_indexed(
                            pass,
                            &pipeline.label,
                            0,
                            0..tunnel_count,
                            tunnel_instance..tunnel_instance + 1,
                        );
                    }
                };
                // In the salon, after its walls.
                let tunnel_late = tunnel_late || !through.whole();
                if !tunnel_late {
                    draw_tunnel(&mut pass);
                }
                let models = |pass: &mut wgpu::RenderPass, wanted: Kind, indoors: bool| {
                    pass.set_vertex_buffer(0, this.vertices.slice(..));
                    pass.set_index_buffer(this.indices.slice(..), wgpu::IndexFormat::Uint32);
                    let mut bound = None;
                    // Whether the museum's own buffers are bound (`stream`).
                    let mut streamed = false;
                    let drawn: Vec<&Draw> = this
                        .draws
                        .iter()
                        .filter(|d| d.kind == wanted && d.indoors() == indoors)
                        .collect();
                    let mut next = 0;
                    while next < drawn.len() {
                        let d = drawn[next];
                        next += 1;
                        // The city goes part by part: a run of its draws with
                        // each part's pipeline in turn, over the part's
                        // range of every model.
                        if wanted != Kind::Fading
                            && MATERIALS[slot_material(d.slot)] == world::material::CITY as i32
                        {
                            let end = drawn[next - 1..]
                                .iter()
                                .take_while(|e| e.slot == d.slot)
                                .count()
                                + next
                                - 1;
                            let run = &drawn[next - 1..end];
                            next = end;
                            // The city is never streamed: its ranges are in
                            // the main buffers, whatever a museum draw before
                            // it left bound.
                            if streamed {
                                streamed = false;
                                pass.set_vertex_buffer(0, this.vertices.slice(..));
                                pass.set_index_buffer(
                                    this.indices.slice(..),
                                    wgpu::IndexFormat::Uint32,
                                );
                            }
                            let base = usize::from(wanted == Kind::Sealed) * mesh::city::PARTS;
                            for part in 0..mesh::city::PARTS {
                                let mut set = false;
                                let pipeline = &this.city[base + part];
                                for e in run {
                                    let l = this.lods[e.model][e.lod];
                                    let before: u32 = l.parts[..part].iter().sum();
                                    if l.parts[part] == 0 || this.skips(part::DRAW_CALLS) {
                                        continue;
                                    }
                                    if !set {
                                        pass.set_pipeline(pipeline);
                                        set = true;
                                    }
                                    crate::gpu::counted(pass, &pipeline.label, 0, |pass| {
                                        pass.draw_indexed(
                                            l.first + before..l.first + before + l.parts[part],
                                            l.base,
                                            e.first..e.first + e.count,
                                        )
                                    });
                                }
                            }
                            bound = None;
                            continue;
                        }
                        if wanted == Kind::Fading {
                            let ice =
                                MATERIALS[slot_material(d.slot)] == world::material::ICE as i32;
                            if (ice && this.skips(part::FADING_ICE))
                                || (!ice && this.skips(part::FADING_PROPS))
                            {
                                continue;
                            }
                        }
                        let pipeline = match wanted {
                            Kind::Sealed => this.sealed[d.slot].as_ref().expect("not the city"),
                            Kind::Solid => this.models[d.slot].as_ref().expect("not the city"),
                            Kind::Fading => this.fading[d.slot]
                                .as_ref()
                                .expect("only the ice fades by pixel"),
                            Kind::Glass => &this.glass[d.slot],
                        };
                        // The fading ice discards: counted, a probe goes first.
                        let probe = this.probes.as_ref().and_then(|p| match wanted {
                            Kind::Fading => p.fading[d.slot].as_ref(),
                            _ => None,
                        });
                        if bound != Some(d.slot) || probe.is_some() {
                            pass.set_pipeline(pipeline);
                            bound = Some(d.slot);
                        }
                        if this.stream.resident[d.model] != streamed {
                            streamed = !streamed;
                            let (vertices, indices) = match &this.stream.buffers {
                                Some((v, i)) if streamed => (v, i),
                                _ => (&this.vertices, &this.indices),
                            };
                            pass.set_vertex_buffer(0, vertices.slice(..));
                            pass.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
                        }
                        let l = this.lods[d.model][d.lod];
                        let count = if this.skips(part::DRAW_CALLS) {
                            0
                        } else {
                            d.count
                        };
                        let draw = |pass: &mut wgpu::RenderPass| {
                            pass.draw_indexed(
                                l.first..l.first + l.count,
                                l.base,
                                d.first..d.first + count,
                            )
                        };
                        if let Some(probe) = probe {
                            pass.set_pipeline(probe);
                            crate::gpu::counted(pass, &probe.label, 0, draw);
                            pass.set_pipeline(pipeline);
                        }
                        crate::gpu::counted(pass, &pipeline.label, 0, draw);
                    }
                };
                if !this.skips(part::MODELS) {
                    if salon_first {
                        models(&mut pass, Kind::Sealed, true);
                        models(&mut pass, Kind::Solid, true);
                    }
                    clip(&mut pass, true);
                    models(&mut pass, Kind::Sealed, false);
                    models(&mut pass, Kind::Solid, false);
                    if !salon_first {
                        models(&mut pass, Kind::Sealed, true);
                        models(&mut pass, Kind::Solid, true);
                    }
                }
                if this.skips(part::QUARTER_MODELS) {
                    pass.set_viewport(0.0, 0.0, this.render as f32, this.render as f32, 0.0, 1.0);
                }
                if !this.skips(part::TERRAIN) && !this.skips(part::TERRAIN_FIRST) {
                    draw_terrain(&mut pass);
                }
                if tunnel_late {
                    draw_tunnel(&mut pass);
                }
                // Contact shadows darken the floor already drawn; the
                // models in front of them hide them by depth.
                if !shadows.is_empty() && !this.skips(part::SHADOWS) {
                    let first = (sprites.len()
                        + shafts.len()
                        + beams.len()
                        + impostors.len()
                        + plumes.len()) as u32;
                    pass.set_pipeline(&this.shadows);
                    pass.set_vertex_buffer(0, this.sprite_buffer.slice(..));
                    let shadows = first..first + shadows.len() as u32;
                    crate::gpu::counted_draw(&mut pass, &this.shadows.label, 0, 0..6, shadows);
                }
                // Then the lamps' pools, over the shadows they would light.
                if !pools.is_empty() && !this.skips(part::POOLS) {
                    let first = (sprites.len()
                        + shafts.len()
                        + beams.len()
                        + impostors.len()
                        + plumes.len()
                        + shadows.len()) as u32;
                    pass.set_pipeline(&this.pools);
                    pass.set_vertex_buffer(0, this.sprite_buffer.slice(..));
                    // Twice: one draw can at most double what it lies on,
                    // too little on the hall's dark, watery walls.
                    for _ in 0..2 {
                        let pools = first..first + pools.len() as u32;
                        crate::gpu::counted_draw(&mut pass, &this.pools.label, 0, 0..6, pools);
                    }
                }
                if !impostors.is_empty() && !this.skips(part::IMPOSTORS) {
                    // Sorted by form as they were uploaded: a draw a run.
                    let first = (sprites.len() + shafts.len() + beams.len()) as u32;
                    pass.set_vertex_buffer(0, this.sprite_buffer.slice(..));
                    let mut start = 0;
                    while start < impostors.len() {
                        let slot = form_slot(&impostors[start]);
                        let end = start
                            + impostors[start..]
                                .iter()
                                .take_while(|i| form_slot(i) == slot)
                                .count();
                        let run = first + start as u32..first + end as u32;
                        if let Some(probes) = &this.probes {
                            pass.set_pipeline(&probes.impostors[slot]);
                            crate::gpu::probe_draw(&mut pass, 0..6, run.clone());
                        }
                        let pipeline = &this.impostors[slot];
                        pass.set_pipeline(pipeline);
                        crate::gpu::counted_draw(&mut pass, &pipeline.label, 0, 0..6, run);
                        start = end;
                    }
                }
                // The open water, before the things that fade into it: it
                // shades only the pixels nothing solid has covered, and the
                // fading models blend over it.
                if outside && !this.skips(part::BACKGROUND) {
                    let water = if this.skips(part::CHEAP_WATER) {
                        &this.background_cheap
                    } else if this.skips(part::SHIMMER_WATER) {
                        &this.background_shimmer
                    } else {
                        &this.backgrounds[sky]
                    };
                    pass.set_pipeline(water);
                    crate::gpu::counted_draw(&mut pass, &water.label, 0, 0..3, 0..1);
                }
                if this.skips(part::QUARTER_MODELS) {
                    let half = this.render as f32 / 2.0;
                    pass.set_viewport(0.0, 0.0, half, half, 0.0, 1.0);
                }
                if !this.skips(part::MODELS) && !this.skips(part::FADING) {
                    models(&mut pass, Kind::Fading, false);
                }
                if !this.skips(part::GLASS) {
                    models(&mut pass, Kind::Glass, false);
                    clip(&mut pass, false);
                    models(&mut pass, Kind::Glass, true);
                    clip(&mut pass, true);
                }
                if this.skips(part::QUARTER_MODELS) {
                    pass.set_viewport(0.0, 0.0, this.render as f32, this.render as f32, 0.0, 1.0);
                }

                if !sprites.is_empty() && !this.skips(part::SPRITES) {
                    // As `cs_sprites` worked them out, before the pass.
                    pass.set_vertex_buffer(0, this.sprite_compute.drawn.slice(..));
                    let n = sprites.len() as u32;
                    if let Some(probes) = &this.probes {
                        pass.set_pipeline(&probes.sprites);
                        crate::gpu::probe_draw(&mut pass, 0..6, 0..n);
                    }
                    pass.set_pipeline(&this.sprites);
                    crate::gpu::counted_draw(&mut pass, &this.sprites.label, 0, 0..6, 0..n);
                }
                if !shafts.is_empty() && !this.skips(part::SHAFTS) && !this.skips(part::SUN_SHAFTS)
                {
                    let first = sprites.len() as u32;
                    pass.set_pipeline(&this.shafts);
                    pass.set_vertex_buffer(0, this.sprite_buffer.slice(..));
                    let shafts = first..first + shafts.len() as u32;
                    crate::gpu::counted_draw(&mut pass, &this.shafts.label, 0, 0..6, shafts);
                }
                if !plumes.is_empty() && !this.skips(part::PLUMES) {
                    let first =
                        (sprites.len() + shafts.len() + beams.len() + impostors.len()) as u32;
                    pass.set_pipeline(&this.plumes);
                    pass.set_vertex_buffer(0, this.sprite_buffer.slice(..));
                    let plumes = first..first + plumes.len() as u32;
                    crate::gpu::counted_draw(
                        &mut pass,
                        &this.plumes.label,
                        0,
                        0..6 * PLUME_SEGMENTS,
                        plumes,
                    );
                }
                if !beams.is_empty() && !this.skips(part::SHAFTS) && !this.skips(part::BEAMS) {
                    let first = (sprites.len() + shafts.len()) as u32;
                    pass.set_pipeline(&this.beams);
                    pass.set_vertex_buffer(0, this.sprite_buffer.slice(..));
                    let beams = first..first + beams.len() as u32;
                    crate::gpu::counted_draw(&mut pass, &this.beams.label, 0, 0..6, beams);
                }
            }
            Ok(())
        });
        result?;
        #[cfg(test)]
        let encode_done = clock.elapsed();
        phase.next(tracing::trace_span!("dive3d submit"));
        gpu.submit(encoder.finish());
        phase.end();
        #[cfg(test)]
        let phases = {
            static SET: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
            *SET.get_or_init(|| std::env::var_os("DIVE3D_PHASES").is_some())
        };
        #[cfg(test)]
        if phases {
            let ms = |d: std::time::Duration| d.as_secs_f64() * 1e3;
            eprintln!(
                "dive3d phases: build {:.3} terrain {:.3} order {:.3} sort {:.3} stage {:.3} upload {:.3} encode {:.3}",
                ms(build_done),
                ms(terrain_done - build_done),
                ms(order_done - terrain_done),
                ms(sort_done - order_done),
                ms(stage_done - sort_done),
                ms(upload_done - stage_done),
                ms(encode_done - upload_done),
            );
        }
        Ok(())
    }

    #[cfg(test)]
    fn read_back(&mut self, gpu: &Graphics, seconds: f64, seed: u64) -> Vec<u8> {
        self.read_back_swiped(gpu, seconds, seed, None)
    }

    /// As [`Self::read_back`], with a swipe on to the next leg `swiped`
    /// seconds before the frame, if given.
    #[cfg(test)]
    fn read_back_swiped(
        &mut self,
        gpu: &Graphics,
        seconds: f64,
        seed: u64,
        swiped: Option<f64>,
    ) -> Vec<u8> {
        self.read_back_sailed(gpu, seconds, seed, swiped, 20.0)
    }

    /// As [`Self::read_back_swiped`], having sailed the last `sail` seconds
    /// first rather than twenty: the cave's crab and the open water's swing
    /// take minutes to come on, and a shot after a short run sees the boat
    /// still straight on its track.
    #[cfg(test)]
    fn read_back_sailed(
        &mut self,
        gpu: &Graphics,
        seconds: f64,
        seed: u64,
        swiped: Option<f64>,
        sail: f64,
    ) -> Vec<u8> {
        // A swipe leaves the voyage a leg on: start afresh before and after.
        if swiped.is_some() {
            self.voyage = Voyage::default();
        }
        // Sail the last stretch first, so the helm has settled as it would
        // have on screen.
        self.draw(gpu, seconds - sail, seed, 0)
            .expect("a 3D dive frame");
        for i in 1..(sail * 30.0) as i32 {
            let at = seconds - sail + f64::from(i) / 30.0;
            if let Some(before) = swiped
                && at - 1.0 / 30.0 < seconds - before
                && at >= seconds - before
            {
                self.voyage.travel(1, at);
            }
            let voyage = self
                .voyage
                .advance(at, (seed % 1_000_003) as f32 / 1_000_003.0);
            self.helm.steer(&self.seabed, voyage, at);
        }
        self.draw(gpu, seconds, seed, 0).expect("a 3D dive frame");
        if swiped.is_some() {
            self.voyage = Voyage::default();
        }
        crate::gpu::read_texture(gpu, &self.sea_texture, self.render)
    }

    /// A quick reference frame: a few draws to settle pipelines and the helm,
    /// then the composed frame. For the documentation sheet and visual
    /// checks, where the exact helm history of `read_back_swiped` is not
    /// needed.
    #[cfg(test)]
    fn read_back_fast(&mut self, gpu: &Graphics, seconds: f64, seed: u64) -> Vec<u8> {
        for (i, at) in [seconds - 3.0, seconds - 1.0, seconds]
            .into_iter()
            .enumerate()
        {
            self.draw(gpu, at, seed, i % crate::visuals::SLOTS)
                .expect("a 3D dive frame");
        }
        crate::gpu::read_texture(gpu, &self.sea_texture, self.render)
    }
}

impl Visual for Nautilus {
    fn render(&mut self, gpu: &Graphics, seconds: f64, seed: u64, frame: usize) -> Result<()> {
        self.draw(gpu, seconds, seed, frame)
    }

    fn texture(&self, _frame: usize) -> wgpu::Texture {
        self.sea_texture.clone()
    }

    fn travel(&mut self, legs: i32) {
        self.voyage.travel(legs, self.seconds);
    }

    /// Every sea of the visit's circuit in turn, halfway through its leg,
    /// clear of the blends into the seas either side; then the salon's
    /// moments ([`salon_steps`]).
    fn diagnose(&mut self, step: usize) -> Option<(String, Option<f64>)> {
        self.visit?;
        let order = &self.seabed.order;
        if let Some(&id) = order.get(step) {
            let clock = crate::voyage::leg_seconds(step, 0.5);
            return Some((
                format!("sea {:02} · {}", step + 1, sea_title(id)),
                Some(clock),
            ));
        }
        let (label, clock) = salon_steps(self.seabed.seed, order)
            .into_iter()
            .nth(step - order.len())?;
        Some((label, Some(clock)))
    }

    fn seas(&self) -> Option<(Vec<&'static str>, usize)> {
        self.visit?;
        let order = &self.seabed.order;
        let leg = (self.voyage.bound(self.seconds) / crate::voyage::LEG).floor() as i64;
        Some((
            order.iter().map(|&id| sea_title(id)).collect(),
            leg.rem_euclid(order.len() as i64) as usize,
        ))
    }

    fn whereabouts(&self) -> Option<String> {
        let visit = self.visit?;
        let pose = self.pose?;
        let [x, y, z] = pose.pos;
        let out = pose.basis[2];
        let heading = out[0].atan2(out[2]).to_degrees().rem_euclid(360.0);
        let b = self.seabed.biome(x, z);
        let sea = biome_name(if b.w > 0.5 { b.b } else { b.a });
        Some(format!(
            "seed {visit} · {sea} · {:.0} s · x {x:.1} y {y:.1} z {z:.1} · {heading:.0}°",
            self.seconds
        ))
    }

    fn set_render_scale(&mut self, gpu: &Graphics, scale: f32) -> bool {
        let render = ((SIZE as f32 * scale).round() as u32).max(2);
        if render == self.render {
            return false;
        }
        self.render = render;
        let size = wgpu::Extent3d {
            width: render,
            height: render,
            depth_or_array_layers: 1,
        };
        let target = |label, format, samples, usage| {
            target_view(&gpu.device, label, render, format, samples, usage)
        };
        self.sea_texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Dive3d sea"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: COLOUR,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        self.resolved = self
            .sea_texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        self.colour = if MULTISAMPLED {
            target(
                "Dive3d colour",
                COLOUR,
                SAMPLES,
                wgpu::TextureUsages::RENDER_ATTACHMENT,
            )
        } else {
            self.resolved.clone()
        };
        self.depth = target(
            "Dive3d depth",
            DEPTH,
            SAMPLES,
            wgpu::TextureUsages::RENDER_ATTACHMENT,
        );
        true
    }
}

/// The pixel limits [`level_of`] picks a coarser model under. Test builds can
/// override them with `DIVE3D_LOD=error,edge` to price a looser selection
/// without a rebuild.
/// The fraction of the panel a test build renders into (`DIVE3D_SCALE`), for
/// pricing resolution without a rebuild. Production always draws it whole.
#[cfg(test)]
fn draw_scale() -> f32 {
    use std::sync::OnceLock;
    static SCALE: OnceLock<f32> = OnceLock::new();
    *SCALE.get_or_init(|| {
        std::env::var("DIVE3D_SCALE")
            .ok()
            .and_then(|v| v.trim().parse::<f32>().ok())
            .unwrap_or(1.0)
            .clamp(0.25, 1.0)
    })
}

fn lod_limits() -> (f32, f32) {
    #[cfg(test)]
    {
        use std::sync::OnceLock;
        static LIMITS: OnceLock<(f32, f32)> = OnceLock::new();
        *LIMITS.get_or_init(|| {
            let mut limits = (LOD_ERROR, LOD_EDGE);
            if let Ok(text) = std::env::var("DIVE3D_LOD")
                && let Some((error, edge)) = text.split_once(',')
            {
                limits.0 = error.trim().parse().unwrap_or(limits.0);
                limits.1 = edge.trim().parse().unwrap_or(limits.1);
            }
            limits
        })
    }
    #[cfg(not(test))]
    {
        (LOD_ERROR, LOD_EDGE)
    }
}

/// The coarsest of a model's levels of detail that looks the same as the
/// full one for this instance, at its distance through the window and
/// through the water: what the fog hides of a difference need not be drawn,
/// so a pixel of error under nine tenths fog is a tenth of a pixel.
fn level_of(lods: &[Lod], i: &Instance, pose: &Pose, sea: f32, haze: f32, bias: f32) -> usize {
    let d = [
        i.rows[0][3] - pose.pos[0],
        i.rows[1][3] - pose.pos[1],
        i.rows[2][3] - pose.pos[2],
    ];
    let out = pose.basis[2];
    let z = d[0] * out[0] + d[1] * out[1] + d[2] * out[2];
    // The longest of the instance's axes, cached at placement in the unused
    // surface.w; instances built directly (the tunnel) still compute it.
    let scale = if i.surface[3] > 0.0 {
        i.surface[3]
    } else {
        (0..3)
            .map(|c| (0..3).map(|r| i.rows[r][c] * i.rows[r][c]).sum::<f32>())
            .fold(0.0, f32::max)
            .sqrt()
    };
    // Pixels of the sea per unit of the model, its nearest point taken as
    // close as its centre less its own size.
    let near = z - scale * 1.5;
    if near <= NEAR {
        return 0;
    }
    // The salon's things are close and lit: at the detail of the sea's view.
    let view = if in_salon(i) { world::VIEW } else { pose.view };
    let unit = (sea * 0.5) / (view * near);
    let pixels = scale * unit;
    // Each of the instance's own axes, for the levels' strays along them.
    let axes = [0, 1, 2].map(|c| {
        (0..3)
            .map(|r| i.rows[r][c] * i.rows[r][c])
            .sum::<f32>()
            .sqrt()
    });
    // Both bounds hold (a stray of (x, y, z) in the model is at most
    // |x|·axis x + |y|·axis y + |z|·axis z in the world, and at most its
    // length times the longest axis): the tighter is taken.
    // What the haze leaves of a difference: the fog over it, out to the
    // sight where it hides it all (`haze` is `world::SIGHT_K` over the sight).
    let clear = 1.0 - world::fog(near, world::SIGHT_K / haze);
    let bias = bias / clear.max(1.0 / 16.0);
    let (error_limit, edge_limit) = lod_limits();
    (1..lods.len())
        .rev()
        .find(|&l| {
            let lod = &lods[l];
            let along = |v: [f32; 3]| (v[0] * axes[0] + v[1] * axes[1] + v[2] * axes[2]) * unit;
            let error = (lod.error * pixels).min(along(lod.reach));
            let edge = (lod.edge * pixels).min(along(lod.span));
            error < error_limit * bias && (lod.stray < LOD_STRAY || edge < edge_limit * bias)
        })
        .unwrap_or(0)
}

fn soft(a: f32, b: f32, v: f32) -> f32 {
    let t = ((v - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn mix3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

/// The colour of the water at `depth` (0 at the surface, 1 far down the abyss),
/// the same ramp as the procedural dive's.
fn water_tone(d: f32) -> [f32; 3] {
    let mut c = mix3(
        [0.11, 0.47, 0.46],
        [0.022, 0.175, 0.200],
        soft(0.0, 0.36, d),
    );
    c = mix3(c, [0.006, 0.052, 0.078], soft(0.30, 0.72, d));
    mix3(c, [0.002, 0.009, 0.020], soft(0.66, 1.08, d))
}

/// The scene's uniforms; `map`, whether this frame has the light map.
fn globals(w: &World, frame: &Frame, map: bool) -> Globals {
    let pose: Pose = w.pose;
    let depth = 1.0 - (-(pose.depth as f32) / 7.0).exp();
    let here = Biome::in_order(f64::from(pose.pos[0]), &w.seabed.order);
    let share = |id: usize| here.weight(id) as f32;
    let cave = share(world::CAVE);
    let arctic = share(world::ARCTIC);
    let blend = |values: [f32; crate::voyage::BIOMES]| {
        values[here.a] + (values[here.b] - values[here.a]) * here.w as f32
    };
    // Each new sea colours the water its own way: the coral reef clear and
    // blue, the sargasso the open ocean's clear blue, the vents nearly black, the brine
    // flats pale and milky, the bloom a deep indigo, the drowned city a
    // dim teal-green.
    let cast = |c: [f32; 3]| {
        let c = mix3(c, [0.10, 0.34, 0.52], share(world::CORAL) * 0.45);
        let c = mix3(c, [0.05, 0.22, 0.46], share(world::SARGASSO) * 0.45);
        let c = mix3(c, [0.030, 0.022, 0.018], share(world::VENTS) * 0.55);
        let c = mix3(c, [0.17, 0.26, 0.25], share(world::BRINE) * 0.40);
        let c = mix3(c, [0.035, 0.045, 0.13], share(world::BLOOM) * 0.55);
        let c = mix3(c, [0.030, 0.105, 0.085], share(world::CITY) * 0.60);
        let c = mix3(c, [0.12, 0.36, 0.28], share(world::MEADOW) * 0.50);
        let c = mix3(c, [0.020, 0.050, 0.075], share(world::SPONGE_REEF) * 0.60);
        let c = mix3(c, [0.04, 0.22, 0.48], share(world::BLUE_HOLE) * 0.50);
        let c = mix3(c, [0.05, 0.22, 0.32], arctic * 0.75);
        mix3(c, [0.030, 0.012, 0.010], cave * 0.85)
    };
    // Down the blue hole's shaft the water darkens to ultramarine and, under
    // the halocline, the sulphide and the fine silt hanging in still water
    // close in the sight. Until near the floor it stays blue, its walls in
    // view: the dark of it is a deep blue, not a grey.
    let murk = share(world::BLUE_HOLE) * soft(4.5, 7.5, pose.depth as f32);
    let water = cast(water_tone(depth));
    let deep = cast(water_tone((depth + 0.30).min(1.1)));
    // The new seas' own tone, over the depth ramp: the bright, clear blue of
    // a shallow tropical reef, the open ocean's deep clear blue under the
    // sargasso's weed, soot at the vents, milk over the brine and
    // indigo in the bloom, and in the drowned city a teal-green warmed a
    // little by the lights of its towers.
    let water = mix3(water, [0.11, 0.46, 0.66], share(world::CORAL) * 0.70);
    let water = mix3(water, [0.07, 0.36, 0.66], share(world::SARGASSO) * 0.70);
    let water = mix3(water, [0.025, 0.030, 0.032], share(world::VENTS) * 0.75);
    let water = mix3(water, [0.18, 0.31, 0.31], share(world::BRINE) * 0.60);
    let water = mix3(water, [0.030, 0.055, 0.13], share(world::BLOOM) * 0.70);
    let water = mix3(water, [0.070, 0.190, 0.150], share(world::CITY) * 0.75);
    // The meadow's water is shallow and green with the grass's light, the
    // glass sponges' cold and grey-blue, and the blue hole's turquoise over
    // its bank and an ever deeper ultramarine down its shaft.
    let hole = mix3(
        [0.10, 0.50, 0.62],
        [0.02, 0.10, 0.36],
        soft(0.25, 0.75, depth),
    );
    let water = mix3(water, [0.20, 0.47, 0.40], share(world::MEADOW) * 0.70);
    let water = mix3(
        water,
        [0.045, 0.105, 0.155],
        share(world::SPONGE_REEF) * 0.75,
    );
    let water = mix3(water, hole, share(world::BLUE_HOLE) * 0.75);
    let water = mix3(water, [0.015, 0.060, 0.20], murk * 0.55);
    let deep = mix3(deep, [0.025, 0.20, 0.38], share(world::CORAL) * 0.65);
    let deep = mix3(deep, [0.010, 0.080, 0.30], share(world::SARGASSO) * 0.70);
    let deep = mix3(deep, [0.005, 0.006, 0.008], share(world::VENTS) * 0.65);
    let deep = mix3(deep, [0.060, 0.130, 0.150], share(world::BRINE) * 0.55);
    let deep = mix3(deep, [0.004, 0.010, 0.040], share(world::BLOOM) * 0.65);
    let deep = mix3(deep, [0.010, 0.040, 0.034], share(world::CITY) * 0.70);
    let deep = mix3(deep, [0.06, 0.24, 0.20], share(world::MEADOW) * 0.60);
    let deep = mix3(
        deep,
        [0.012, 0.032, 0.060],
        share(world::SPONGE_REEF) * 0.70,
    );
    let deep = mix3(deep, [0.008, 0.035, 0.16], share(world::BLUE_HOLE) * 0.65);
    let deep = mix3(deep, [0.004, 0.020, 0.090], murk * 0.65);
    // Over the trench the water is clear, and daylight reaches its walls;
    // the shallow reef gets a little more of it, the vents almost none.
    let sun = (-depth * 4.3).exp()
        * (1.0 - 0.95 * cave)
        * (1.0 + 1.8 * share(world::TRENCH))
        * (1.0 + 0.30 * share(world::CORAL))
        * (1.0 + 0.50 * share(world::SARGASSO))
        * (1.0 - 0.55 * share(world::VENTS))
        * (1.0 - 0.60 * share(world::CITY))
        * (1.0 + 0.40 * share(world::MEADOW))
        * (1.0 - 0.25 * share(world::SPONGE_REEF))
        * (1.0 + 0.30 * share(world::BLUE_HOLE))
        * (1.0 - 0.45 * murk);
    let lamp = 0.22 + 0.95 * soft(0.12, 0.70, depth);
    let [right, up, out] = pose.basis;
    let in_boat = |v: [f32; 3]| {
        [
            right[0] * v[0] + up[0] * v[1] + out[0] * v[2],
            right[1] * v[0] + up[1] * v[1] + out[1] * v[2],
            right[2] * v[0] + up[2] * v[1] + out[2] * v[2],
        ]
    };
    // The searchlight is mounted on the hull and turns with the boat.
    let lamp_dir = {
        let d = in_boat([0.30, -0.45, 1.0]);
        let l = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        [d[0] / l, d[1] / l, d[2] / l]
    };
    let mount = in_boat([-0.35, 0.40, 0.0]);
    let lamp_origin = [
        pose.pos[0] + mount[0],
        pose.pos[1] + mount[1],
        pose.pos[2] + mount[2],
    ];
    let sun_dir = {
        let d = world::SUN;
        let l = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        [d[0] / l, d[1] / l, d[2] / l]
    };
    let cam = pose.pos;
    // Water takes red light first, then green, blue last: the deeper the
    // window, the bluer the daylight that reaches it.
    let below = (pose.depth as f32).max(0.0);
    let tint = [
        (-(below - 1.0) * 0.32).exp(),
        (-(below - 1.0) * 0.05).exp(),
        (-(below - 1.0) * 0.07).exp(),
    ];
    // Over the reef the sea is a few metres deep and clear, and the daylight
    // keeps a little more of its reds than deeper down: enough that the
    // corals' ochres and mauves show, not so much that they read as paint
    // beside the other seas.
    let coral = share(world::CORAL);
    let tint = [
        tint[0] * (1.0 + 0.12 * coral),
        tint[1] * (1.0 - 0.02 * coral),
        tint[2] * (1.0 + 0.02 * coral),
    ];
    // The trench's water is clear, so its far wall shows across the gulf,
    // as is the open ocean's under the sargasso's weed; the vents' plumes
    // thicken it. The drowned
    // city's water is clear enough that its towers stand as silhouettes
    // across the avenue and their windows show from much further.
    // The haze reaches the water's full colour at the sea's sight
    // (`world::SIGHT`), where the placers stop placing.
    let haze = world::SIGHT_K / (blend(world::SIGHT) * (1.0 - 0.3 * murk));
    // How much this sea has a sky the water can open on to: the shallow seas
    // can through Snell's window, the polar ice through its leads; the cave,
    // the deep, the bloom, the drowned city and the glass sponges cannot;
    // the museum's roofs leave it a little, over its forecourt.
    let sky = blend([
        1.0, 0.75, 0.60, 0.18, 0.0, 0.0, 0.65, 0.45, 1.0, 1.0, 0.0, 0.85, 0.0, 0.0, 1.0, 0.0, 0.9,
        0.3,
    ]);

    // The lights that matter most: nearest what the window looks at, a
    // little way out from it, weighed by their reach.
    let ahead = [
        cam[0] + out[0] * 1.5,
        cam[1] + out[1] * 1.5,
        cam[2] + out[2] * 1.5,
    ];
    let mut lights: Vec<_> = frame.model_lights(map).collect();
    lights.sort_by(|a, b| {
        let score = |l: &world::Light| {
            let d = [
                l.pos[0] - ahead[0],
                l.pos[1] - ahead[1],
                l.pos[2] - ahead[2],
            ];
            let score = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt() / l.range;
            // The hull's lamps light what passes close by: after the lights
            // that reach the view's middle (`world::Light::hull`).
            if l.hull { score + 2.0 } else { score }
        };
        score(a).total_cmp(&score(b))
    });
    let v4 = |v: [f32; 3]| [v[0], v[1], v[2], 0.0];
    let mut order = [[0.0; 4]; 5];
    for (i, &id) in w.seabed.order.iter().enumerate() {
        order[i / 4][i % 4] = id as f32;
    }
    let mut g = Globals {
        camera: [cam[0], cam[1], cam[2], w.t],
        // The boat's way through the water, x and z, for the streaks of
        // what it passes (`vs_sprite`).
        view: [pose.view, NEAR, pose.vel[0], pose.vel[2]],
        right: v4(right),
        up: v4(up),
        out: v4(out),
        lamp_origin: v4(lamp_origin),
        sun: [sun_dir[0], sun_dir[1], sun_dir[2], sun],
        water: [water[0], water[1], water[2], haze],
        deep: [deep[0], deep[1], deep[2], pose.depth as f32],
        lamp: [lamp_dir[0], lamp_dir[1], lamp_dir[2], lamp],
        // The drowned city's glow in the water, low along the horizon.
        levels: [w.surface(), w.vault(), w.ice(), share(world::CITY)],
        world: [
            w.seabed.seed,
            share(world::ATLANTIS) + 1.8 * cave,
            cave,
            arctic,
        ],
        counts: [lights.len().min(8) as f32, 0.0, 0.0, 0.0],
        tint: v4(tint),
        ice: [0.0; 4],
        lights: [[0.0; 4]; 8],
        light_colours: [[0.0; 4]; 8],
        order,
        sky: [here.a as f32, here.b as f32, here.w as f32, sky],
        salon: world::salon::globals(&pose),
        floor_map: {
            let [x, z] = FloorLight::middle(cam);
            [x, z, FLOOR_MAP_HALF, 0.0]
        },
    };
    for (i, l) in lights.iter().take(8).enumerate() {
        g.lights[i] = [l.pos[0], l.pos[1], l.pos[2], l.range];
        g.light_colours[i] = [l.colour[0], l.colour[1], l.colour[2], l.phase];
    }
    g
}

/// `DIVE3D_STATS`, read once instead of on every produced draw.
fn stats() -> bool {
    static STATS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *STATS.get_or_init(|| std::env::var_os("DIVE3D_STATS").is_some())
}

/// Render a single frame synchronously, for the design previews.
#[cfg(test)]
pub fn render_once(seconds: f64, seed: u64) -> Result<Vec<u8>> {
    let gpu = crate::gpu::headless()?;
    let mut scene = Nautilus::new(&gpu)?;
    Ok(scene.read_back(&gpu, seconds, seed))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The benchmark's salon steps land on what they are named for.
    #[test]
    fn salon_steps_are_what_they_say() {
        use helm::windows::{Window, look};
        let seabed = Seabed::new(0, seed_of(0));
        let steps = salon_steps(seabed.seed, &seabed.order);
        let changes = (1..seabed.order.len() as i64)
            .filter(|&b| {
                let window = |leg| helm::windows::window(seabed.seed, leg);
                window(b - 1) != window(b)
            })
            .count();
        assert_eq!(steps.len(), 4 + 2 * changes - 1, "{steps:?}");
        let at = |clock: f64| look(seabed.seed, crate::voyage::base(clock));
        let bow = at(steps[0].1);
        assert!(bow.settled() && bow.to == Window::Bow, "{bow:?}");
        let stern = at(steps[1].1);
        assert!(stern.settled() && stern.to == Window::Stern, "{stern:?}");
        let closing = at(steps[2].1);
        assert!(!closing.settled() && !closing.blind(), "{closing:?}");
        assert!((0.25..0.35).contains(&closing.s), "{closing:?}");
        let shut = at(steps[3].1);
        assert!(shut.blind(), "{shut:?}");
        for (label, clock) in &steps[4..] {
            let look = at(*clock);
            let s = if label.contains("closing") {
                0.30
            } else {
                0.70
            };
            assert!(!look.settled() && !look.blind(), "{label}: {look:?}");
            assert!((look.s - s).abs() < 0.05, "{label}: {look:?}");
        }
    }

    fn leg(n: f64) -> f64 {
        crate::voyage::LEG / crate::voyage::SPEED * (n + 0.35)
    }

    /// Every instance a voyage places has a pipeline made for it: its material
    /// is one of [`MATERIALS`], and the ones that can fade (only the ice does)
    /// are the ones `fading` is compiled for. The pipelines no placer reaches
    /// are not compiled (start-up time), so this is what keeps a new material
    /// or animation from being drawn with the wrong shader. `DIVE3D_SLOTS=1`
    /// prints which pipelines the voyage used.
    /// The museum's models, baked into `mesh::baked::FILE`, are what they
    /// build to now. `DIVE3D_BAKE=1` bakes them again first.
    ///
    /// Not byte for byte: the file is baked on one machine and checked on
    /// others, and floating point that rounds differently on arm64 and x86
    /// tips a few of the simplifier's choices. The models, their levels and
    /// every level's vertex and index counts must match exactly; a level's
    /// error to a part in a thousand; and of the vertex and index bytes, no
    /// more than one in ten thousand may differ (about one in fifty
    /// thousand do between a Mac and Linux). A changed model changes far
    /// more than that.
    #[test]
    fn museum_models_are_baked() {
        let baked = mesh::baked::bake();
        if std::env::var_os("DIVE3D_BAKE").is_some() {
            std::fs::write(mesh::baked::FILE, &baked).expect("writing the baked models");
        }
        let file = std::fs::read(mesh::baked::FILE).expect("the baked models");
        let again = "DIVE3D_BAKE=1 cargo test --release museum_models_are_baked";
        let (had, has) = (mesh::baked::read(&file), mesh::baked::read(&baked));
        let names = |m: &[(mesh::Model, Vec<mesh::baked::Level>)]| {
            m.iter().map(|(model, _)| *model).collect::<Vec<_>>()
        };
        assert_eq!(
            names(&had),
            names(&has),
            "the museum's models changed: {again}"
        );
        let (mut bytes, mut differ) = (0usize, 0usize);
        for ((model, old), (_, new)) in had.iter().zip(&has) {
            assert_eq!(old.len(), new.len(), "{model:?}'s levels changed: {again}");
            for (k, (a, b)) in old.iter().zip(new).enumerate() {
                assert!(
                    a.vertex_count() == b.vertex_count() && a.index_count() == b.index_count(),
                    "{model:?} level {k} changed: {again}"
                );
                assert!(
                    (a.error - b.error).abs() <= 1e-3 * a.error.abs().max(1e-6),
                    "{model:?} level {k}'s error changed: {again}"
                );
                for (x, y) in [(a.vertices, b.vertices), (a.indices, b.indices)] {
                    bytes += x.len();
                    differ += x.iter().zip(y).filter(|(p, q)| p != q).count();
                }
            }
        }
        assert!(
            differ * 10_000 <= bytes,
            "{differ} of {bytes} bytes of the museum's models changed: {again}"
        );
    }

    /// The museum's models and paintings come in a piece a frame, each scan
    /// with its coarser levels, and go again once it is behind: the library
    /// is left as it was and the bind group shows the stand-in again.
    #[test]
    fn stream_comes_and_goes() {
        if std::fs::metadata(mesh::baked::FILE).is_ok_and(|m| m.len() == 0) {
            return;
        }
        let gpu = crate::gpu::headless().expect("a GPU adapter");
        let mut scene = Nautilus::new(&gpu).expect("a 3D dive");
        let before = scene.lods.clone();
        let mut frames = 0;
        let mut slowest = std::time::Duration::ZERO;
        let mut regrouped = 0;
        while !scene.stream.complete() {
            let started = std::time::Instant::now();
            regrouped += usize::from(scene.stream.step(&gpu, &mut scene.lods, true));
            slowest = slowest.max(started.elapsed());
            if std::env::var_os("DIVE3D_STREAM_STEPS").is_some() {
                eprintln!("stream step {frames}: {} us", started.elapsed().as_micros());
            }
            frames += 1;
            assert!(frames < 1000, "the museum never finishes coming in");
        }
        // Every model, the paintings' texture, every painting, and the view
        // swapped in.
        let pieces = mesh::Model::streamed().count() + 1 + paintings::PAINTINGS.len() + 1;
        assert_eq!(frames, pieces);
        assert_eq!(regrouped, 1);
        eprintln!("the museum came in over {frames} frames, the slowest {slowest:?}");
        for model in mesh::Model::streamed() {
            let lods = &scene.lods[model.index()];
            assert!(scene.stream.resident[model.index()]);
            assert!(
                lods.iter().all(|l| l.count > 0),
                "{model:?} has an empty level"
            );
            if model.is_scan() {
                assert_eq!(lods.len(), mesh::LODS);
                // Each level coarser and further from the full scan.
                for pair in lods.windows(2) {
                    assert!(
                        pair[1].count < pair[0].count,
                        "{model:?} {:?}",
                        lods.iter().map(|l| (l.count, l.error)).collect::<Vec<_>>()
                    );
                    assert!(
                        pair[1].error > pair[0].error,
                        "{model:?} {:?}",
                        lods.iter().map(|l| (l.count, l.error)).collect::<Vec<_>>()
                    );
                }
            } else {
                assert_eq!(lods.len(), 1);
            }
        }
        assert!(scene.stream.step(&gpu, &mut scene.lods, false));
        assert!(!scene.stream.holding());
        for (now, was) in scene.lods.iter().zip(&before) {
            assert_eq!(now.len(), was.len());
            for (a, b) in now.iter().zip(was) {
                assert_eq!((a.first, a.count, a.base), (b.first, b.count, b.base));
            }
        }
        assert!(scene.stream.resident.iter().all(|r| !r));
    }

    #[test]
    fn every_instance_has_a_pipeline() {
        use std::collections::BTreeSet;
        let library = mesh::Library::shared();
        for (model, lods) in mesh::Model::ALL.iter().zip(&library.lods) {
            for l in lods {
                let parts: u32 = l.parts.iter().sum();
                assert_eq!(
                    parts != 0,
                    model.is_city(),
                    "{model:?}: parts are for the city"
                );
                assert!(
                    parts == 0 || parts == l.count,
                    "{model:?}: its parts cover its indices"
                );
            }
        }
        let mut used: BTreeSet<(u8, usize, usize, usize)> = BTreeSet::new();
        let mut glass = BTreeSet::new();
        for visit in [0u64, 500_000] {
            let seed = seed_of(visit);
            let seabed = Seabed::new(visit, seed);
            let mut voyage = Voyage::default();
            let mut helm = Helm::default();
            let mut frame = Frame::new();
            let mut cache = StaticCache::default();
            // Every leg of the circuit, at a few moments each.
            let step = crate::voyage::LEG / crate::voyage::SPEED / 5.0;
            for n in 0..(crate::voyage::BIOMES * 5) {
                let seconds = f64::from(n as u32) * step + 0.5 * step;
                let at = voyage.advance(seconds, seed);
                let pose = helm.steer(&seabed, at, seconds);
                let world = World {
                    seabed: &seabed,
                    pose,
                    t: seconds as f32,
                    slack: 0.0,
                };
                world::build(&world, &mut frame, &mut cache);
                for (model, list) in frame.solid.iter().enumerate() {
                    for i in list {
                        let material = i.extra[0].round() as i32;
                        assert!(
                            MATERIALS.contains(&material),
                            "{:?} has material {material}, which has no pipeline",
                            mesh::Model::ALL[model]
                        );
                        if material == world::material::CITY as i32 {
                            // Drawn part by part, by the one pipeline set.
                            assert!(
                                mesh::Model::ALL[model].is_city(),
                                "a city material on a model with no parts"
                            );
                            assert!(
                                i.extra[1] < 0.5 && i.anim[0] == 0.0,
                                "the city neither animates nor stands on the seabed"
                            );
                        }
                        let kind = u8::from(ice_sheet(i));
                        used.insert((
                            kind,
                            material_slot(i),
                            usize::from(i.extra[1] > 0.5),
                            anim_slot(i),
                        ));
                    }
                }
                for list in &frame.glass {
                    for i in list {
                        let combo = (i.extra[0].round() as i32, i.anim[0].round() as i32);
                        assert!(GLASS.contains(&combo), "glass {combo:?} has no pipeline");
                        glass.insert(glass_slot(i));
                    }
                }
            }
        }
        if std::env::var("DIVE3D_SLOTS").is_ok() {
            println!("solid (fading?, material slot, grounded, anim slot): {used:?}");
            println!("glass (model, material, anim): {glass:?}");
        }
    }

    /// Whatever can be seen through a window's opening and between its
    /// shutters, all the way across the salon, is in the part of the frame
    /// the sea is drawn in ([`world::salon::sea_shows`]).
    #[test]
    fn the_sea_is_drawn_where_it_shows() {
        let seabed = Seabed::new(0, seed_of(0));
        let steps = salon_steps(seabed.seed, &seabed.order);
        let (mut seen, mut clipped) = (0, 0);
        for (_, clock) in &steps[2..] {
            for k in -40..=40 {
                let seconds = clock + f64::from(k) * 0.5;
                let voyage = Voyage::default().advance(seconds, seabed.seed);
                let pose = Helm::default().steer(&seabed, voyage, seconds);
                let shows = world::salon::sea_shows(&pose);
                let through = Through::new(&pose, shows);
                if through.whole() {
                    continue;
                }
                clipped += 1;
                for [x, y] in world::salon::sights(&pose) {
                    seen += 1;
                    let shown = shows.is_some_and(|[left, low, right, high]| {
                        (left..=right).contains(&x) && (low..=high).contains(&y)
                    });
                    assert!(shown, "({x}, {y}) at {seconds} shows, outside {shows:?}");
                }
            }
        }
        assert!(
            clipped > 100 && seen > 1000,
            "{clipped} poses, {seen} sights"
        );
    }

    /// Everything the salon places is marked as the salon's and has a
    /// salon pipeline: still, of one of [`SALON_MATERIALS`], or plain glass.
    #[test]
    fn the_salon_has_its_own_pipelines() {
        let seabed = Seabed::new(0, seed_of(0));
        let mut voyage = Voyage::default();
        let mut helm = Helm::default();
        let at = voyage.advance(60.0, seed_of(0));
        let mut pose = helm.steer(&seabed, at, 60.0);
        pose.indoors = true;
        let world = World {
            seabed: &seabed,
            pose,
            t: 60.0,
            slack: 0.0,
        };
        let mut frame = Frame::new();
        let mut placed = 0;
        world::salon::salon(&world, &mut frame);
        for i in frame.solid.iter().flatten() {
            placed += 1;
            assert!(in_salon(i), "a salon model not marked as the salon's");
            let material = i.extra[0].round() as i32;
            assert!(
                SALON_MATERIALS.contains(&material) && i.anim[0] == 0.0,
                "material {material}, anim {}: no salon pipeline",
                i.anim[0]
            );
            assert!(pipeline_slot(i) >= SALON_SLOT);
        }
        for i in frame.glass.iter().flatten() {
            assert!(in_salon(i), "salon glass not marked as the salon's");
            assert_eq!((i.extra[0], i.anim[0]), (0.0, 0.0), "salon glass");
            assert_eq!(glass_slot(i), GLASS.len());
        }
        assert!(placed > 100, "the salon placed {placed} models");
    }

    /// A skip mask from the environment: decimal, or hexadecimal after `0x`.
    /// Unreadable text reads as 0, as `DIVE3D_SKIP` always has.
    fn mask(text: &str) -> u64 {
        let text = text.trim();
        text.strip_prefix("0x").map_or_else(
            || text.parse().unwrap_or(0),
            |hex| u64::from_str_radix(hex, 16).unwrap_or(0),
        )
    }

    /// The middle of a set of frame times or paired deltas. A desktop doing
    /// other work throws the occasional multi-millisecond spike; the median
    /// reports the typical frame, where the mean reports the interference.
    fn median(values: &mut [f64]) -> f64 {
        values.sort_by(f64::total_cmp);
        let middle = values.len() / 2;
        if values.len().is_multiple_of(2) {
            (values[middle - 1] + values[middle]) / 2.0
        } else {
            values[middle]
        }
    }

    /// Write a frame of every place in [`places::all`] to `DIVE3D_SHOTS_DIR`,
    /// with a contact sheet of them all and an `index.html` naming each.
    /// `DIVE3D_SHOTS_OFFSETS=0,0.3,0.6,0.9` shoots each place again that many
    /// seconds later, as `<name>+<offset>s.png`: a short sequence, to see
    /// that what the shader moves (a jellyfish's stroke) does move.
    #[test]
    #[ignore = "writes debugging screenshots; set DIVE3D_SHOTS_DIR"]
    fn screenshots() {
        let Ok(dir) = std::env::var("DIVE3D_SHOTS_DIR") else {
            return;
        };
        let dir = std::path::Path::new(&dir);
        std::fs::create_dir_all(dir).expect("a directory for the screenshots");
        let only = std::env::var("DIVE3D_SHOTS").unwrap_or_default();
        let offsets: Vec<f64> = std::env::var("DIVE3D_SHOTS_OFFSETS")
            .ok()
            .map(|list| {
                list.split(',')
                    .filter_map(|v| v.trim().parse().ok())
                    .collect()
            })
            .unwrap_or_default();
        let places: Vec<_> = places::all()
            .into_iter()
            .filter(|p| p.name.contains(only.as_str()))
            .flat_map(|p| {
                if offsets.is_empty() {
                    return vec![(p, None)];
                }
                offsets
                    .iter()
                    .map(|&o| {
                        let later = places::Place {
                            name: format!("{}+{o}s", p.name),
                            leg: p.leg,
                            seed: p.seed,
                            swiped: p.swiped,
                        };
                        (later, Some(o))
                    })
                    .collect()
            })
            .collect();
        let gpu = crate::gpu::headless().expect("a GPU adapter");
        let mut scene = Nautilus::new(&gpu).expect("a 3D dive");
        if let Ok(skip) = std::env::var("DIVE3D_SKIP") {
            scene.skip = mask(&skip);
        }
        if let Ok(skip) = std::env::var("DIVE3D_SKIP_EFFECTS") {
            scene.skip_effects = mask(&skip);
        }
        if let Ok(skip) = std::env::var("DIVE3D_SKIP_ELEMENTS") {
            scene.skip_elements = mask(&skip);
        }
        let render = scene.render;
        const THUMB: u32 = 360;
        const ACROSS: u32 = 4;
        // Minutes of voyage before each shot, so the boat is set across the
        // cave's tunnel, or swung off its track, as it would be on screen.
        const SAIL: f64 = 300.0;
        let rows = (places.len() as u32).div_ceil(ACROSS).max(1);
        let mut sheet = image::RgbaImage::new(THUMB * ACROSS, THUMB * rows);
        let mut html = String::from(
            "<!doctype html><meta charset=utf-8><title>Dive screenshots</title>\n\
             <style>body{background:#111;color:#ddd;font:14px sans-serif;display:flex;\
             flex-wrap:wrap;gap:12px}figure{margin:0}img{width:360px}</style>\n",
        );
        for (i, (place, offset)) in places.iter().enumerate() {
            let pixels = scene.read_back_sailed(
                &gpu,
                place.seconds() + offset.unwrap_or(0.0),
                place.seed,
                place.swiped,
                SAIL,
            );
            let frame = image::RgbaImage::from_raw(render, render, pixels).expect("a whole frame");
            let file = format!("{}.png", place.name);
            if let Some(at) = scene.whereabouts() {
                println!("{}: {at}", place.name);
            }
            frame.save(dir.join(&file)).expect("a screenshot");
            let thumb = image::imageops::resize(
                &frame,
                THUMB,
                THUMB,
                image::imageops::FilterType::Triangle,
            );
            let (x, y) = (i as u32 % ACROSS * THUMB, i as u32 / ACROSS * THUMB);
            image::imageops::overlay(&mut sheet, &thumb, i64::from(x), i64::from(y));
            html += &format!(
                "<figure><a href=\"{file}\"><img src=\"{file}\"></a>\
                 <figcaption>{i}: {} (leg {:.2}, seed {})</figcaption></figure>\n",
                place.name, place.leg, place.seed
            );
            println!("{i:3}: {}", place.name);
        }
        sheet.save(dir.join("sheet.png")).expect("a contact sheet");
        std::fs::write(dir.join("index.html"), html).expect("an index");
    }

    /// Write frames from every leg of the voyage to `DIVE3D_PREVIEW_DIR`.
    #[test]
    #[ignore = "writes design previews; set DIVE3D_PREVIEW_DIR"]
    fn previews() {
        let Ok(dir) = std::env::var("DIVE3D_PREVIEW_DIR") else {
            return;
        };
        let gpu = crate::gpu::headless().expect("a GPU adapter");
        let mut scene = Nautilus::new(&gpu).expect("a 3D dive");
        if let Ok(skip) = std::env::var("DIVE3D_SKIP") {
            scene.skip = skip.parse().unwrap_or(0);
        }
        if let Ok(skip) = std::env::var("DIVE3D_SKIP_EFFECTS") {
            scene.skip_effects = mask(&skip);
        }
        if let Ok(skip) = std::env::var("DIVE3D_SKIP_ELEMENTS") {
            scene.skip_elements = mask(&skip);
        }
        let render = scene.render;
        let seed: u64 = std::env::var("DIVE3D_PREVIEW_SEED")
            .ok()
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(0);
        let offsets: Vec<f64> = std::env::var("DIVE3D_PREVIEW_OFFSETS")
            .ok()
            .map(|list| {
                list.split(',')
                    .filter_map(|v| v.trim().parse().ok())
                    .collect()
            })
            .unwrap_or_else(|| vec![0.0]);
        // `DIVE3D_PREVIEW_ONLY=sargasso,hole` keeps only those seas.
        let only = std::env::var("DIVE3D_PREVIEW_ONLY").unwrap_or_default();
        for n in 0..crate::voyage::BIOMES {
            let name = Biome::at((n as f64 + 0.5) * crate::voyage::LEG, seed_of(seed)).a;
            let name = places::biome_name(name);
            if !only.is_empty() && !only.split(',').any(|o| o.trim() == name) {
                continue;
            }
            for (k, offset) in offsets.iter().enumerate() {
                let pixels = scene.read_back(&gpu, leg(n as f64) + offset, seed);
                let path = std::path::Path::new(&dir).join(format!("{n}-{name}-{k}.png"));
                let image =
                    image::RgbaImage::from_raw(render, render, pixels).expect("a whole frame");
                let image = if render == SIZE {
                    image
                } else {
                    image::imageops::resize(
                        &image,
                        SIZE,
                        SIZE,
                        image::imageops::FilterType::Triangle,
                    )
                };
                image.save(&path).expect("a preview image");
            }
        }
    }

    /// What a frame costs when there is nothing in it, split into the parts
    /// `draw` runs before it submits: the scene build, the seabed's tiles, the
    /// staging and the submission. The Pi has no timer queries, so the parts
    /// are timed on the CPU around one another.
    #[test]
    #[ignore = "a benchmark; needs a working GPU adapter"]
    fn fixed_cost() {
        let gpu = crate::gpu::headless().expect("a GPU adapter");
        let mut scene = Nautilus::new(&gpu).expect("a 3D dive");
        let seconds = leg(1.0) + 2.0;
        for _ in 0..20 {
            scene.draw(&gpu, seconds, 0, 0).expect("a frame");
            gpu.device.poll(wgpu::PollType::wait_indefinitely()).ok();
        }
        const FRAMES: usize = 200;
        let wait = |gpu: &crate::gpu::Graphics| {
            gpu.device.poll(wgpu::PollType::wait_indefinitely()).ok();
        };
        let bench = |name: &str, f: &mut dyn FnMut()| {
            let begun = std::time::Instant::now();
            for _ in 0..FRAMES {
                f();
            }
            println!(
                "  {name:>20}: {:6.3} ms",
                begun.elapsed().as_secs_f64() * 1e3 / FRAMES as f64
            );
        };
        println!("adapter: {}, profiler: {}", gpu.adapter, gpu.profiling());
        // The whole draw with the pass left out: build, staging, uploads and
        // the submission of an empty command buffer.
        scene.skip = part::SEA;
        bench("empty sea", &mut || {
            scene.draw(&gpu, seconds, 0, 0).expect("a frame");
            wait(&gpu);
        });
        // The command buffer alone.
        bench("submit only", &mut || {
            let encoder = gpu
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("Empty"),
                });
            gpu.submit(encoder.finish());
            wait(&gpu);
        });
        // A pass that only clears, to price the pass itself.
        bench("clear pass", &mut || {
            let mut encoder = gpu
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("Clear"),
                });
            {
                let _pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("Clear"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &scene.resolved,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &scene.depth,
                        depth_ops: Some(wgpu::Operations {
                            load: wgpu::LoadOp::Clear(0.0),
                            store: wgpu::StoreOp::Discard,
                        }),
                        stencil_ops: None,
                    }),
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
            }
            gpu.submit(encoder.finish());
            wait(&gpu);
        });
        // The scene build on its own, with the voyage and helm held still.
        let at = scene.voyage.advance(seconds, 0.0);
        let pose = scene.helm.steer(&scene.seabed, at, seconds);
        let world = World {
            seabed: &scene.seabed,
            pose,
            t: seconds as f32,
            slack: 0.0,
        };
        bench("world::build", &mut || {
            world::build(&world, &mut scene.frame, &mut StaticCache::default())
        });
        // The seabed's tiles, as the draw asks for them: all in place after the
        // warmup, so this is the steady-state cost.
        let ground = &scene.ground;
        bench("terrain::update", &mut || {
            scene.terrain.update(&world, |slot, points| {
                let at = slot as usize * terrain::VERTICES * std::mem::size_of::<terrain::Point>();
                gpu.queue
                    .write_buffer(ground, at as u64, bytemuck::cast_slice(points));
            });
        });
        // And the whole frame, for reference.
        scene.skip = 0;
        bench("everything", &mut || {
            scene.draw(&gpu, seconds, 0, 0).expect("a frame");
            wait(&gpu);
        });
    }

    /// Price every switch the renderer has, in one build and one process: each
    /// pass-level part (`DIVE3D_SKIP`) and each model group or sprite kind
    /// (`DIVE3D_SKIP_EFFECTS`) is left out in turn, over every leg, and the
    /// table prints the typical frame, the delta against everything and the
    /// share of the frame it accounts for. `seen` is how many instances or
    /// sprites of that group the measured frames held: a near-zero delta with
    /// a small `seen` means the effect was barely in view, not that it is free.
    ///
    /// Times and deltas are medians, not means: a desktop doing other work
    /// throws the occasional multi-millisecond spike, and the median reports
    /// the frame rather than the interference.
    ///
    /// Variants are interleaved round-robin, in a fresh order each round, so
    /// they all see the same frames. Each variant frame is paired with an
    /// `everything` frame drawn immediately before or after it (alternating),
    /// and the delta is the pair's difference, so drift cancels. The two
    /// `check:` rows repeat `everything` and `capsules` (which draws nothing)
    /// to show the noise floor: on a desktop they are the resolution limit,
    /// not a result.
    /// The Nautilus's draws for the Pi estimate (`deploy/pi-estimate.sh`):
    /// every draw's pixels in a few moments of every sea, written to
    /// `target/pi-estimate/dive3d.tsv` for `estimate.py` to price with the Pi
    /// compiler's numbers. The adapter must count fragments (lavapipe does).
    /// `PI_ESTIMATE_MOMENTS` moments a sea, 6 s apart (default 3).
    #[test]
    #[ignore = "writes the Pi estimate's counts; needs pipeline statistics"]
    fn pi_estimate() {
        let gpu = crate::gpu::headless().expect("a GPU adapter");
        // Before the scene, which compiles the probes only when counting.
        assert!(
            crate::gpu::start_counting(&gpu.device),
            "this adapter cannot count fragments ({})",
            gpu.adapter
        );
        let moments: usize = std::env::var("PI_ESTIMATE_MOMENTS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(3);
        let mut scene = Nautilus::new(&gpu).expect("a 3D dive");
        let mut out = String::from("scene\tmoment\tframe\tlabel\tcovered\tkept\n");
        for n in 0..crate::voyage::BIOMES {
            let name = places::biome_name(Biome::at((n as f64 + 0.5) * crate::voyage::LEG, 0.0).a);
            for k in 0..moments {
                let at = leg(n as f64) + k as f64 * 6.0;
                // Settled first: the static cache and the seabed's tiles
                // filled in, as they are after a moment's sailing.
                for i in 0..8 {
                    scene
                        .draw(&gpu, at - 0.8 + f64::from(i) * 0.1, 0, 0)
                        .expect("a frame");
                }
                crate::gpu::take_counts(&gpu);
                scene.draw(&gpu, at, 0, 0).expect("a frame");
                for (label, covered, kept) in crate::gpu::take_counts(&gpu) {
                    out.push_str(&format!(
                        "dive3d\t{name} +{}s\t0\t{label}\t{covered}\t{kept}\n",
                        k * 6
                    ));
                }
            }
        }
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target/pi-estimate");
        std::fs::create_dir_all(&dir).expect("an output directory");
        std::fs::write(dir.join("dive3d.tsv"), out).expect("the counts");
    }

    #[test]
    #[ignore = "a benchmark; needs a working GPU adapter"]
    fn effect_cost() {
        use std::collections::HashMap;

        let started = std::time::Instant::now();
        let gpu = crate::gpu::headless().expect("a GPU adapter");
        println!("adapter: {}, profiler: {}", gpu.adapter, gpu.profiling());
        println!(
            "pass/probe/light rows are bits of DIVE3D_SKIP; model/sprite rows are bits of \
             DIVE3D_SKIP_EFFECTS (see dive3d::part and dive3d::effect)"
        );
        let mut scene = Nautilus::new(&gpu).expect("a 3D dive");
        let mut plain = Nautilus::with_plain_textures(&gpu).expect("a 3D dive");

        // The grouping is the measurement's foundation: every model has
        // exactly one group, every group has at least one model, and the four
        // sprite kinds are all named.
        let mut from_models = 0u64;
        for model in 0..mesh::Model::ALL.len() {
            let bit = model_bit(model);
            assert!(
                effect::MODEL_GROUPS.iter().any(|&(_, b, _, _)| b == bit),
                "model {model} ({:?}) has no group",
                mesh::Model::ALL[model]
            );
            from_models |= bit;
        }
        assert_eq!(from_models, effect::MODEL_BITS, "every group has a model");
        for &(name, bit, _, _) in effect::MODEL_GROUPS {
            let models = (0..mesh::Model::ALL.len())
                .filter(|&m| model_bit(m) == bit)
                .count();
            assert!(models > 0, "model group {name} is empty");
        }
        let mut from_kinds = 0u64;
        for (kind, bit) in [
            (0.0, effect::MOTES),
            (1.0, effect::BUBBLES),
            (2.0, effect::GLOWS),
            (3.0, effect::EMBERS),
        ] {
            assert_eq!(sprite_bit(kind), bit, "sprite kind {kind} moved");
            from_kinds |= bit;
        }
        assert_eq!(from_kinds, effect::SPRITE_BITS, "every sprite kind named");
        assert_eq!(
            from_models | from_kinds,
            effect::ALL,
            "every effect bit is covered"
        );

        // Every flag: pass-level parts first, then the model groups and sprite
        // kinds. Names keep the two masks apart.
        let mut variants: Vec<(String, u64, u64, bool)> = [
            // Variant 0 is the reference every other row is a delta against.
            ("everything", 0),
            ("pass: sea", part::SEA),
            ("pass: terrain", part::TERRAIN),
            ("pass: opaque models", part::MODELS),
            ("pass: glass models", part::GLASS),
            ("pass: fading models", part::FADING),
            ("pass: cheap water", part::CHEAP_WATER),
            ("pass: shimmer water", part::SHIMMER_WATER),
            ("underwater grade", part::UNDERWATER_GRADE),
            ("terrain facets", part::TERRAIN_FACETS),
            ("sediment", part::SEDIMENT),
            ("debris", part::DEBRIS),
            ("abyss glow", part::ABYSS_GLOW),
            ("pass: fading ice", part::FADING_ICE),
            ("pass: fading props", part::FADING_PROPS),
            ("probe: depth-first draws", part::DEPTH_FIRST_DRAWS),
            ("probe: terrain first", part::TERRAIN_FIRST),
            ("probe: tunnel first", part::TUNNEL_FIRST),
            ("pass: sprites", part::SPRITES),
            ("pass: point lights", part::LIGHTS),
            ("pass: sun shafts", part::SUN_SHAFTS),
            ("pass: searchlight beams", part::BEAMS),
            ("pass: shafts and beams", part::SHAFTS),
            ("pass: vent plumes", part::PLUMES),
            ("pass: contact shadows", part::SHADOWS),
            ("pass: lamplight pools", part::POOLS),
            ("pass: corner mask", part::MASK),
            ("pass: cave tunnel", part::TUNNEL),
            ("pass: open water", part::BACKGROUND),
            ("pass: model geometry", part::DRAW_CALLS),
            ("probe: full detail", part::FULL_DETAIL),
            ("probe: coarsest detail", part::COARSE_DETAIL),
            ("probe: quarter pixels", part::QUARTER),
            ("probe: quarter model pixels", part::QUARTER_MODELS),
            ("probe: no noise", part::NO_NOISE),
            ("light: cheap models", part::CHEAP_MODELS),
            ("light: cheap terrain", part::CHEAP_TERRAIN),
            ("light: cheap background", part::CHEAP_BACKGROUND),
            (
                "light: all cheap",
                part::CHEAP_MODELS | part::CHEAP_TERRAIN | part::CHEAP_BACKGROUND,
            ),
        ]
        .into_iter()
        .map(|(name, part)| (name.to_string(), part, 0, false))
        .collect();
        variants.extend(
            effect::MODEL_GROUPS
                .iter()
                .map(|&(name, bit, _, _)| (format!("model: {name}"), 0, bit, false)),
        );
        variants.extend(
            effect::SPRITE_GROUPS
                .iter()
                .map(|&(name, bit, _)| (format!("sprite: {name}"), 0, bit, false)),
        );
        // `plain` is a separately built scene, not a mask bit: its row is the
        // old flat-grey-texture comparison, interleaved like the rest.
        variants.push((
            "scene: plain textures".to_string(),
            part::PLAIN_TEXTURES,
            0,
            true,
        ));
        // Two rows that should read zero: the noise floor and any bias the
        // comparison itself has, printed rather than assumed away.
        variants.push(("check: everything again".to_string(), 0, 0, false));
        variants.push((
            "check: capsules again".to_string(),
            0,
            effect::CAPSULES,
            false,
        ));

        // Warm every leg and every pipeline, so no variant pays a one-off the
        // others do not.
        let legs: Vec<f64> = (0..crate::voyage::BIOMES).map(|n| n as f64).collect();
        let frames = 8;
        let span = crate::voyage::LEG / crate::voyage::SPEED;
        let warm = |scene: &mut Nautilus| {
            for n in 0..legs.len() {
                for i in 0..3 {
                    scene
                        .draw(&gpu, leg(n as f64) + f64::from(i) * 0.75, 0, 0)
                        .expect("a warm frame");
                    gpu.device.poll(wgpu::PollType::wait_indefinitely()).ok();
                }
            }
        };
        warm(&mut scene);
        warm(&mut plain);

        // The moments every variant will be measured at, spread through each
        // leg rather than through its first second, so effects that come and
        // go along the voyage are all in the sample.
        let rounds = legs.len() * frames;
        let at = |round: usize| {
            let n = round / frames;
            let i = round % frames;
            let seconds = leg(n as f64) + (i as f64 + 0.5) * span * 0.65 / frames as f64;
            (seconds, i)
        };

        // What the measured frames hold, from the same moments with
        // everything on, drawn once uncounted: `seen` is only a guide to
        // whether an effect was in view at all.
        let mut model_seen: HashMap<u64, usize> = HashMap::new();
        let mut sprite_seen: HashMap<u64, usize> = HashMap::new();
        // Fading instances by material (index into `MATERIALS`), to see which
        // blend pass the 2.62 ms is made of.
        let mut fade_seen: HashMap<usize, usize> = HashMap::new();
        let mut unknown = 0usize;
        scene.skip = 0;
        scene.skip_effects = 0;
        for round in 0..rounds {
            let (seconds, i) = at(round);
            scene
                .draw(&gpu, seconds, 0, i % crate::visuals::SLOTS)
                .expect("a counting frame");
            gpu.device.poll(wgpu::PollType::wait_indefinitely()).ok();
            for lists in [&scene.frame.solid, &scene.frame.glass] {
                for (model, list) in lists.iter().enumerate() {
                    *model_seen.entry(model_bit(model)).or_default() += list.len();
                }
            }
            for sprite in &scene.frame.sprites {
                let bit = sprite_bit(sprite.tint[3]);
                if bit == 0 {
                    unknown += 1;
                } else {
                    *sprite_seen.entry(bit).or_default() += 1;
                }
            }
            for d in scene.draws.iter().filter(|d| d.kind == Kind::Fading) {
                *fade_seen.entry(slot_material(d.slot)).or_default() += d.count as usize;
            }
        }
        assert_eq!(unknown, 0, "a sprite kind outside the four named ones");
        let mut fade_line = String::new();
        for (slot, n) in &fade_seen {
            fade_line += &format!(" {}={}", MATERIALS[*slot], n);
        }
        println!("fading instances by material, all sampled frames:{fade_line}");

        // Paired round-robin: each round draws every variant once at the same
        // moment of the voyage, in a fresh random order. Each variant frame is
        // paired with an "everything" frame immediately before or after it,
        // alternating by round, and the delta is the pair's difference: drift
        // and the machine's mood cancel instead of reading as an effect.
        let mut times: Vec<Vec<f64>> = (0..variants.len())
            .map(|_| Vec::with_capacity(rounds))
            .collect();
        let mut deltas: Vec<Vec<f64>> = (0..variants.len())
            .map(|_| Vec::with_capacity(rounds))
            .collect();
        let mut baseline_times: Vec<f64> = Vec::with_capacity(rounds * variants.len());
        let run = |scene: &mut Nautilus, seconds: f64, slot: usize, part: u64, effects: u64| {
            scene.skip = part;
            scene.skip_effects = effects;
            let begun = std::time::Instant::now();
            scene.draw(&gpu, seconds, 0, slot).expect("a frame");
            gpu.device.poll(wgpu::PollType::wait_indefinitely()).ok();
            begun.elapsed().as_secs_f64()
        };
        let mut order: Vec<usize> = (0..variants.len()).collect();
        let mut shuffle = 0x9e37_79b9_7f4a_7c15u64;
        for round in 0..rounds {
            let (seconds, i) = at(round);
            let slot = i % crate::visuals::SLOTS;
            // The first draw at a new moment builds the seabed's tiles (and
            // the tunnel, when it has moved on): do one untimed frame in each
            // scene first, so whichever pair happens to run first does not
            // absorb that one-off cost.
            for settled in [&mut scene, &mut plain] {
                settled.skip = 0;
                settled.skip_effects = 0;
                settled
                    .draw(&gpu, seconds, 0, slot)
                    .expect("a settling frame");
                gpu.device.poll(wgpu::PollType::wait_indefinitely()).ok();
            }
            for k in (1..order.len()).rev() {
                shuffle ^= shuffle << 13;
                shuffle ^= shuffle >> 7;
                shuffle ^= shuffle << 17;
                order.swap(k, (shuffle % (k as u64 + 1)) as usize);
            }
            for &v in &order {
                let (_, part_skip, effect_skip, is_plain) = &variants[v];
                let (baseline, taken) = if (round + v) % 2 == 0 {
                    let baseline = run(&mut scene, seconds, slot, 0, 0);
                    let target = if *is_plain { &mut plain } else { &mut scene };
                    let taken = run(target, seconds, slot, *part_skip, *effect_skip);
                    (baseline, taken)
                } else {
                    let target = if *is_plain { &mut plain } else { &mut scene };
                    let taken = run(target, seconds, slot, *part_skip, *effect_skip);
                    let baseline = run(&mut scene, seconds, slot, 0, 0);
                    (baseline, taken)
                };
                times[v].push(taken);
                deltas[v].push(taken - baseline);
                baseline_times.push(baseline);
            }
        }
        let everything = median(&mut baseline_times) * 1e3;

        let mut rows: Vec<(String, f64, f64, Option<usize>)> = variants
            .iter()
            .enumerate()
            .skip(1)
            .map(|(v, (name, _, effect_skip, _))| {
                let seen = if *effect_skip != 0 {
                    Some(
                        model_seen.get(effect_skip).copied().unwrap_or(0)
                            + sprite_seen.get(effect_skip).copied().unwrap_or(0),
                    )
                } else {
                    None
                };
                (
                    name.clone(),
                    median(&mut times[v]) * 1e3,
                    median(&mut deltas[v]) * 1e3,
                    seen,
                )
            })
            .collect();
        rows.sort_by(|a, b| a.2.total_cmp(&b.2));
        println!();
        println!(
            "{:<38} {:>9} {:>9} {:>8} {:>7}",
            "effect left out", "ms", "delta ms", "share", "seen"
        );
        println!("{}", "-".repeat(76));
        println!(
            "{:<38} {:>9.2} {:>+9.2} {:>7.1}% {:>7}",
            "everything", everything, 0.0, 0.0, "-"
        );
        for (name, ms, delta, seen) in &rows {
            let seen = seen.map_or_else(|| "-".to_string(), |n| n.to_string());
            println!(
                "{:<38} {:>9.2} {:>+9.2} {:>7.1}% {:>7}",
                name,
                ms,
                delta,
                -delta / everything * 100.0,
                seen
            );
        }
        println!("{}", "-".repeat(76));
        println!(
            "everything: {everything:.2} ms; {} variants x {rounds} paired frames over {} legs, \
             round-robin; {:.1} s",
            variants.len(),
            legs.len(),
            started.elapsed().as_secs_f64()
        );
    }

    /// How much of the panel each part of the frame actually covers: with the
    /// part left out, the difference is the pixels it was shading.
    #[test]
    #[ignore = "needs a GPU adapter"]
    fn coverage() {
        let gpu = crate::gpu::headless().expect("a GPU adapter");
        let mut scene = Nautilus::new(&gpu).expect("a 3D dive");
        let at = leg(1.0) + 2.0;
        let render = scene.render;
        let shot = |scene: &mut Nautilus, skip: u64| -> Vec<u8> {
            scene.skip = skip;
            for i in 0..8 {
                scene
                    .draw(&gpu, at - 0.8 + f64::from(i) * 0.1, 0, 0)
                    .expect("a frame");
            }
            scene.draw(&gpu, at, 0, 0).expect("a frame");
            crate::gpu::read_texture(&gpu, &scene.sea_texture, render)
        };
        let all = shot(&mut scene, 0);
        println!("coverage of {} pixels", render * render);
        for (name, skip) in [
            ("terrain", part::TERRAIN),
            ("models", part::MODELS),
            ("glass", part::GLASS),
            ("sprites", part::SPRITES),
            ("shafts", part::SHAFTS),
        ] {
            let without = shot(&mut scene, skip);
            let differing = all
                .as_chunks::<4>()
                .0
                .iter()
                .zip(without.as_chunks::<4>().0)
                .filter(|(a, b)| a != b)
                .count();
            println!(
                "coverage {name:>10}: {differing:>7} px ({:.1}%)",
                differing as f64 * 100.0 / f64::from(render * render)
            );
        }
        scene.skip = 0;
    }

    /// Time the scene per leg, on whatever adapter is present.
    #[test]
    #[ignore = "a benchmark; needs a working GPU adapter"]
    fn frame_time() {
        let gpu = crate::gpu::headless().expect("a GPU adapter");
        println!("adapter: {}, profiler: {}", gpu.adapter, gpu.profiling());
        let mut scene = Nautilus::new(&gpu).expect("a 3D dive");
        // Same binary, different feature set: useful without rebuilding.
        // `DIVE3D_SKIP` is the pass-level mask, `DIVE3D_SKIP_EFFECTS` the
        // model-group/sprite-kind mask; both take decimal or 0x hexadecimal.
        if let Ok(skip) = std::env::var("DIVE3D_SKIP") {
            scene.skip = mask(&skip);
        }
        if let Ok(skip) = std::env::var("DIVE3D_SKIP_EFFECTS") {
            scene.skip_effects = mask(&skip);
        }
        if let Ok(skip) = std::env::var("DIVE3D_SKIP_ELEMENTS") {
            scene.skip_elements = mask(&skip);
        }
        println!(
            "skip {:#x} (DIVE3D_SKIP), effects {:#x} (DIVE3D_SKIP_EFFECTS)",
            scene.skip, scene.skip_effects
        );
        scene.draw(&gpu, 0.0, 0, 0).expect("a frame");
        gpu.device.poll(wgpu::PollType::wait_indefinitely()).ok();
        let frames = 60;
        let mut total = 0.0;
        for n in 0..crate::voyage::BIOMES {
            let name = places::biome_name(Biome::at((n as f64 + 0.5) * crate::voyage::LEG, 0.0).a);
            let (mut cpu, mut drawn) = (0.0, 0.0);
            for i in 0..frames {
                let seconds = leg(n as f64) + i as f64 * 0.25;
                let begun = std::time::Instant::now();
                let at = scene.voyage.advance(seconds, 0.0);
                let pose = scene.helm.steer(&scene.seabed, at, seconds);
                let world = World {
                    seabed: &scene.seabed,
                    pose,
                    t: seconds as f32,
                    slack: 0.0,
                };
                world::build(&world, &mut scene.frame, &mut StaticCache::default());
                cpu += begun.elapsed().as_secs_f64();
                // The frame proper, which builds the scene again itself.
                let begun = std::time::Instant::now();
                scene
                    .draw(&gpu, seconds, 0, i % crate::visuals::SLOTS)
                    .expect("a frame");
                gpu.device.poll(wgpu::PollType::wait_indefinitely()).ok();
                drawn += begun.elapsed().as_secs_f64();
            }
            let mean = drawn / frames as f64;
            total += mean;
            let count: usize = scene.frame.solid.iter().map(Vec::len).sum::<usize>()
                + scene.frame.glass.iter().map(Vec::len).sum::<usize>();
            println!(
                "dive3d frame, {name}: mean {:.3} ms, scene building {:.3} ms, {count} instances, {} sprites",
                mean * 1e3,
                cpu / frames as f64 * 1e3,
                scene.frame.sprites.len()
            );
        }
        println!(
            "dive3d frame: mean {:.3} ms",
            total / crate::voyage::BIOMES as f64 * 1e3
        );
    }
    /// Time specific seeds of every scene at several places inside each leg:
    /// the regression bench for hotspots, not just the leg average.
    ///
    /// `DIVE3D_HOTSPOT_SEEDS=0,250000,500000,750000` chooses visits (the
    /// voyage seed is the visit modulo 1,000,003); `DIVE3D_HOTSPOT_PLACES`
    /// chooses fractions through each leg; `DIVE3D_HOTSPOT_FRAMES` sets the
    /// samples; `DIVE3D_HOTSPOT_SCENES` limits it to some seas, and
    /// `DIVE3D_SKIP`/`DIVE3D_SKIP_EFFECTS` leave parts out as in
    /// `frame_time`. Writes CSV to `DIVE3D_HOTSPOT_DIR` when set.
    #[test]
    #[ignore = "a benchmark; needs a working GPU adapter"]
    fn hotspots() {
        let gpu = crate::gpu::headless().expect("a GPU adapter");
        println!("adapter: {}, profiler: {}", gpu.adapter, gpu.profiling());
        let list = |name: &str, default: &[f64]| -> Vec<f64> {
            std::env::var(name).map_or_else(
                |_| default.to_vec(),
                |text| {
                    text.split(',')
                        .filter_map(|v| v.trim().parse().ok())
                        .collect()
                },
            )
        };
        let seeds: Vec<u64> = list(
            "DIVE3D_HOTSPOT_SEEDS",
            &[0.0, 250_000.0, 500_000.0, 750_000.0],
        )
        .into_iter()
        .map(|v| v as u64)
        .collect();
        let places = list("DIVE3D_HOTSPOT_PLACES", &[0.15, 0.45, 0.85]);
        // `DIVE3D_HOTSPOT_SCENES=coral,city` times only those seas.
        let scenes: Vec<String> = std::env::var("DIVE3D_HOTSPOT_SCENES")
            .map(|text| text.split(',').map(|s| s.trim().to_string()).collect())
            .unwrap_or_default();
        let frames = std::env::var("DIVE3D_HOTSPOT_FRAMES")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(6usize);
        let span = crate::voyage::LEG / crate::voyage::SPEED;
        // `DIVE3D_COUNTERS=name,name` counts those V3D counters a frame
        // at every place (the names `v3d_perf_counters` lists).
        let counter_names: Vec<String> = std::env::var("DIVE3D_COUNTERS")
            .map(|text| text.split(',').map(|s| s.trim().to_string()).collect())
            .unwrap_or_default();
        let perfmon = (!counter_names.is_empty()).then(|| {
            let names: Vec<&str> = counter_names.iter().map(String::as_str).collect();
            crate::v3d_perf::Perfmon::start(&names)
                .expect("DIVE3D_COUNTERS needs the Pi's V3D and counters it knows")
        });
        let mut rows = Vec::new();
        for &visit in &seeds {
            // Every leg of this visit's circuit, named by the biome it settles
            // in: the circuit is shuffled per visit, so a leg is not a biome.
            let legs: Vec<&str> = (0..crate::voyage::BIOMES)
                .map(|n| {
                    places::biome_name(
                        Biome::at((n as f64 + 0.5) * crate::voyage::LEG, seed_of(visit)).a,
                    )
                })
                .collect();
            let mut scene = Nautilus::new(&gpu).expect("a 3D dive");
            if let Ok(skip) = std::env::var("DIVE3D_SKIP") {
                scene.skip = mask(&skip);
            }
            if let Ok(skip) = std::env::var("DIVE3D_SKIP_EFFECTS") {
                scene.skip_effects = mask(&skip);
            }
            if let Ok(skip) = std::env::var("DIVE3D_SKIP_ELEMENTS") {
                scene.skip_elements = mask(&skip);
            }
            // Build the seabed and warm its pipelines before timing it.
            for i in 0..4 {
                scene
                    .draw(&gpu, leg(0.0) + f64::from(i) * 0.1, visit, 0)
                    .expect("a warm frame");
                gpu.device.poll(wgpu::PollType::wait_indefinitely()).ok();
            }
            for (n, name) in legs.iter().enumerate() {
                if !scenes.is_empty() && !scenes.iter().any(|s| s == name) {
                    continue;
                }
                for &place in &places {
                    let seconds = leg(n as f64) + place.clamp(0.0, 0.99) * span;
                    for i in 0..3 {
                        scene
                            .draw(&gpu, seconds + f64::from(i) * 0.02, visit, i as usize)
                            .expect("a warm frame");
                        gpu.device.poll(wgpu::PollType::wait_indefinitely()).ok();
                    }
                    let mut total = 0.0;
                    let mut worst: f64 = 0.0;
                    let busy = crate::gpu::engine_busy();
                    let counted = perfmon.as_ref().and_then(|p| p.read());
                    for i in 0..frames {
                        let begun = std::time::Instant::now();
                        scene
                            .draw(
                                &gpu,
                                seconds + i as f64 * 0.02,
                                visit,
                                i % crate::visuals::SLOTS,
                            )
                            .expect("a frame");
                        gpu.device.poll(wgpu::PollType::wait_indefinitely()).ok();
                        let ms = begun.elapsed().as_secs_f64() * 1e3;
                        total += ms;
                        worst = worst.max(ms);
                    }
                    // The Pi's two engines' busy time a frame, geometry and
                    // pixels; not known elsewhere.
                    let (bin, render) = match (busy, crate::gpu::engine_busy()) {
                        (Some(a), Some(b)) => (
                            (b.0 - a.0) as f64 / 1e6 / frames as f64,
                            (b.1 - a.1) as f64 / 1e6 / frames as f64,
                        ),
                        _ => (f64::NAN, f64::NAN),
                    };
                    let counts: Vec<f64> = match (counted, perfmon.as_ref().and_then(|p| p.read()))
                    {
                        (Some(a), Some(b)) => a
                            .iter()
                            .zip(&b)
                            .map(|(a, b)| (b - a) as f64 / frames as f64)
                            .collect(),
                        _ => Vec::new(),
                    };
                    let count: usize = scene.frame.solid.iter().map(Vec::len).sum::<usize>()
                        + scene.frame.glass.iter().map(Vec::len).sum::<usize>();
                    rows.push((
                        visit,
                        n,
                        name.to_string(),
                        place,
                        total / frames as f64,
                        worst,
                        count,
                        scene.frame.sprites.len(),
                        bin,
                        render,
                        counts,
                    ));
                }
            }
        }
        rows.sort_by(|a, b| b.4.total_cmp(&a.4));
        println!(
            "{:>8}  {:<9} {:>5} {:>8} {:>8} {:>7} {:>7} {:>7} {:>9}",
            "seed",
            "scene",
            "place",
            "mean_ms",
            "worst_ms",
            "inst",
            "sprite",
            "bin_ms",
            "render_ms"
        );
        for r in rows.iter().take(20) {
            println!(
                "{:>8}  {:<9} {:>5.2} {:>8.2} {:>8.2} {:>7} {:>7} {:>7.2} {:>9.2}",
                r.0, r.2, r.3, r.4, r.5, r.6, r.7, r.8, r.9
            );
            if !r.10.is_empty() {
                let each: Vec<String> = counter_names
                    .iter()
                    .zip(&r.10)
                    .map(|(name, v)| format!("{name} {v:.0}"))
                    .collect();
                println!("{:>18} a frame: {}", "", each.join(", "));
            }
        }
        println!("{} hotspots measured", rows.len());
        if let Ok(dir) = std::env::var("DIVE3D_HOTSPOT_DIR") {
            let mut csv = String::from(
                "seed,scene,place,mean_ms,worst_ms,instances,sprites,bin_ms,render_ms",
            );
            for name in &counter_names {
                csv.push(',');
                csv.push_str(name);
            }
            csv.push('\n');
            for r in &rows {
                csv.push_str(&format!(
                    "{},{},{:.2},{:.3},{:.3},{},{},{:.3},{:.3}",
                    r.0, r.2, r.3, r.4, r.5, r.6, r.7, r.8, r.9
                ));
                for v in &r.10 {
                    csv.push_str(&format!(",{v:.0}"));
                }
                csv.push('\n');
            }
            std::fs::write(std::path::Path::new(&dir).join("hotspots.csv"), csv)
                .expect("a hotspot CSV");
        }
    }

    /// One tiled reference image of every place in `places::all()` — every
    /// scene, every moment of the voyage, and every effect we shoot — for the
    /// docs and for comparing a visual change at a glance. Regenerate with
    /// `DIVE3D_SHEET=docs/dive3d-scenes.png cargo test --release
    /// dive3d::tests::scenes_sheet -- --ignored`.
    /// Every model alone before the window in the shallows' clear water, in
    /// a grid labelled with its name, for looking each over:
    /// `DIVE3D_MODELS=sheet.png`.
    #[test]
    #[ignore = "writes an image; needs a working GPU adapter"]
    fn models_sheet() {
        let Ok(path) = std::env::var("DIVE3D_MODELS") else {
            return;
        };
        let gpu = crate::gpu::headless().expect("a GPU adapter");
        let mut scene = Nautilus::new(&gpu).expect("a 3D dive");
        let render = scene.render;
        // `DIVE3D_MODELS_ONLY=18,21` draws only those, larger.
        let only: Vec<usize> = std::env::var("DIVE3D_MODELS_ONLY")
            .ok()
            .map(|v| v.split(',').filter_map(|n| n.trim().parse().ok()).collect())
            .unwrap_or_default();
        let chosen: Vec<usize> = if only.is_empty() {
            (0..mesh::Model::ALL.len()).collect()
        } else {
            only
        };
        let tile = if chosen.len() < 13 { 400u32 } else { 200 };
        // A few at a time are each shown four ways ([`world::STAGE_VIEW`]).
        let views = if chosen.len() <= 3 { 4 } else { 1 };
        let chosen: Vec<(usize, usize)> = chosen
            .iter()
            .flat_map(|&n| (0..views).map(move |v| (n, v)))
            .collect();
        let all = chosen.len() as u32;
        let across = all.min(12);
        // The museum's exhibits are streamed in only as it nears: drawn on
        // its leg.
        let museum = (0..crate::voyage::BIOMES)
            .find(|&n| {
                Biome::at((n as f64 + 0.5) * crate::voyage::LEG, seed_of(0)).a == world::MUSEUM
            })
            .expect("a museum leg");
        let rows = all.div_ceil(across);
        let mut sheet = image::RgbaImage::new(across * tile, rows * tile);
        let names: Vec<String> = mesh::Model::ALL.iter().map(|m| format!("{m:?}")).collect();
        for (slot, &(n, view)) in chosen.iter().enumerate() {
            world::STAGE.store(n, std::sync::atomic::Ordering::Relaxed);
            world::STAGE_VIEW.store(view, std::sync::atomic::Ordering::Relaxed);
            let at = if mesh::Model::ALL[n].is_streamed() {
                leg(museum as f64)
            } else {
                leg(0.0)
            };
            let pixels = scene.read_back(&gpu, at, 0);
            let image = image::RgbaImage::from_raw(render, render, pixels).expect("a whole frame");
            let image =
                image::imageops::resize(&image, tile, tile, image::imageops::FilterType::Triangle);
            let n = slot as u32;
            image::imageops::overlay(
                &mut sheet,
                &image,
                i64::from(n % across * tile),
                i64::from(n / across * tile),
            );
        }
        world::STAGE.store(usize::MAX, std::sync::atomic::Ordering::Relaxed);
        world::STAGE_VIEW.store(0, std::sync::atomic::Ordering::Relaxed);
        sheet.save(&path).expect("the model sheet");
        let listed: Vec<String> = names
            .iter()
            .enumerate()
            .map(|(n, name)| format!("{n} {name} {:?}", mesh::bounds(n)))
            .collect();
        std::fs::write(format!("{path}.txt"), listed.join("\n")).expect("the names");
    }

    #[test]
    #[ignore = "writes the documentation contact sheet; set DIVE3D_SHEET"]
    fn scenes_sheet() {
        let Ok(path) = std::env::var("DIVE3D_SHEET") else {
            return;
        };
        let gpu = crate::gpu::headless().expect("a GPU adapter");
        let mut scene = Nautilus::new(&gpu).expect("a 3D dive");
        let places = places::all();
        let tile: u32 = std::env::var("DIVE3D_SHEET_TILE")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(280);
        let across: u32 = std::env::var("DIVE3D_SHEET_COLS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(7);
        let rows = (places.len() as u32).div_ceil(across);
        let mut sheet = image::RgbaImage::new(tile * across, tile * rows);
        for (i, place) in places.iter().enumerate() {
            let pixels = scene.read_back_swiped(&gpu, place.seconds(), place.seed, place.swiped);
            let frame = image::RgbaImage::from_raw(SIZE, SIZE, pixels).expect("a whole frame");
            let thumb =
                image::imageops::resize(&frame, tile, tile, image::imageops::FilterType::Triangle);
            let (x, y) = (i as u32 % across * tile, i as u32 / across * tile);
            image::imageops::overlay(&mut sheet, &thumb, i64::from(x), i64::from(y));
            println!("{i:3}: {}", place.name);
        }
        let path = std::path::Path::new(&path);
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).expect("a directory for the sheet");
        }
        sheet.save(path).expect("the documentation sheet");
        let file = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("dive3d-scenes.png");
        let mut html = format!(
            "<!doctype html><meta charset=utf-8><title>Dive3D scenes</title>\n\
             <style>body{{background:#111;color:#ddd;font:13px system-ui,sans-serif;margin:24px}}\
             h1{{font-size:18px}} .grid{{display:grid;grid-template-columns:repeat({across},280px);gap:10px}}\
             figure{{margin:0}} .tile{{width:280px;height:280px;background-image:url({file});\
             background-repeat:no-repeat}} figcaption{{padding:4px 0;color:#bbb}}\
             code{{color:#9cf}}</style>\n<h1>Nautilus: every scene and effect</h1>\n\
             <p>One sheet, regenerated by <code>DIVE3D_SHEET=docs/dive3d-scenes.png cargo test --release dive3d::tests::scenes_sheet -- --ignored</code>.</p>\n<div class=grid>\n"
        );
        for (i, place) in places.iter().enumerate() {
            let (x, y) = (i as u32 % across * tile, i as u32 / across * tile);
            html += &format!(
                "<figure><div class=tile style=\"background-position:-{x}px -{y}px\"></div>\
                 <figcaption>{i}: {name}</figcaption></figure>\n",
                name = place.name
            );
        }
        html += "</div>\n";
        std::fs::write(path.with_extension("html"), html).expect("the scene index");
        println!(
            "wrote {} ({} x {})",
            path.display(),
            sheet.width(),
            sheet.height()
        );
    }

    /// The same three demanding scenes under each lighting path, tiled for a
    /// visual comparison: rich, cheap models, cheap terrain, both, triplanar.
    /// Regenerate with `DIVE3D_QUALITY_SHEET=docs/dive3d-lighting.png ...`.
    #[test]
    #[ignore = "writes a lighting comparison sheet; set DIVE3D_QUALITY_SHEET"]
    fn quality_sheet() {
        let Ok(path) = std::env::var("DIVE3D_QUALITY_SHEET") else {
            return;
        };
        let gpu = crate::gpu::headless().expect("a GPU adapter");
        let mut scene = Nautilus::new(&gpu).expect("a 3D dive");
        let render = scene.render;
        let places = [
            (
                "shallows",
                places::all()
                    .into_iter()
                    .find(|p| p.name == "0-shallows-middle")
                    .unwrap(),
            ),
            (
                "forest",
                places::all()
                    .into_iter()
                    .find(|p| p.name == "1-forest-middle")
                    .unwrap(),
            ),
            (
                "atlantis",
                places::all()
                    .into_iter()
                    .find(|p| p.name == "4-atlantis-middle")
                    .unwrap(),
            ),
        ];
        let variants: [(&str, u64); 4] = [
            ("rich", 0),
            ("cheap model light", part::CHEAP_MODELS),
            ("cheap terrain light", part::CHEAP_TERRAIN),
            ("both cheap", part::CHEAP_MODELS | part::CHEAP_TERRAIN),
        ];
        let tile = 360;
        let across = places.len() as u32;
        let mut sheet = image::RgbaImage::new(tile * across, tile * variants.len() as u32);
        for (row, (name, skip)) in variants.iter().enumerate() {
            scene.skip = *skip;
            for (col, (_, place)) in places.iter().enumerate() {
                let pixels = scene.read_back_fast(&gpu, place.seconds(), place.seed);
                let frame = image::RgbaImage::from_raw(render, render, pixels).expect("a frame");
                let thumb = image::imageops::resize(
                    &frame,
                    tile,
                    tile,
                    image::imageops::FilterType::Triangle,
                );
                image::imageops::overlay(
                    &mut sheet,
                    &thumb,
                    i64::from(col as u32 * tile),
                    i64::from(row as u32 * tile),
                );
                println!("{name}: {}", place.name);
            }
        }
        scene.skip = 0;
        let path = std::path::Path::new(&path);
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).expect("a directory for the sheet");
        }
        sheet.save(path).expect("the comparison sheet");
        let file = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("dive3d-lighting.png");
        let mut html = format!(
            "<!doctype html><meta charset=utf-8><title>Dive3D lighting</title>\n\
             <style>body{{background:#111;color:#ddd;font:13px system-ui,sans-serif;margin:24px}}\
             table{{border-collapse:collapse}} td{{padding:4px;vertical-align:top}}\
             .tile{{width:360px;height:360px;background-image:url({file});background-repeat:no-repeat}}\
             th{{text-align:left;padding:4px}} code{{color:#9cf}}</style>\n\
             <h1>Nautilus lighting paths</h1>\n<p>Rich, then each cheaper path, over the same three places.\
             Regenerate with <code>DIVE3D_QUALITY_SHEET=docs/dive3d-lighting.png cargo test --release dive3d::tests::quality_sheet -- --ignored</code>.</p>\n<table><tr><th></th>"
        );
        for (name, _) in &places {
            html += &format!("<th>{name}</th>");
        }
        html += "</tr>\n";
        for (row, (name, _)) in variants.iter().enumerate() {
            html += &format!("<tr><th>{name}</th>");
            for col in 0..places.len() {
                let (x, y) = (col as u32 * tile, row as u32 * tile);
                html += &format!(
                    "<td><div class=tile style=\"background-position:-{x}px -{y}px\"></div></td>"
                );
            }
            html += "</tr>\n";
        }
        html += "</table>\n";
        std::fs::write(path.with_extension("html"), html).expect("the lighting index");
        println!(
            "wrote {} ({} x {})",
            path.display(),
            sheet.width(),
            sheet.height()
        );
    }
    /// Price the work moved to (or proposed for) the CPU, without a GPU:
    /// caustic generation, a visit's seabed and the per-frame scene build.
    #[test]
    #[ignore = "a CPU benchmark; no GPU needed"]
    fn cpu_cost() {
        let begun = std::time::Instant::now();
        for _ in 0..100 {
            std::hint::black_box(caustic_texels());
        }
        println!(
            "cpu caustic tile (256x256): {:.3} ms",
            begun.elapsed().as_secs_f64() * 1e3 / 100.0
        );
        let begun = std::time::Instant::now();
        for visit in 0..20 {
            std::hint::black_box(Seabed::new(visit, visit as f32 / 20.0));
        }
        println!(
            "cpu new seabed: {:.3} ms",
            begun.elapsed().as_secs_f64() * 1e3 / 20.0
        );
        let seabed = Seabed::new(0, 0.0);
        let mut voyage = Voyage::default();
        let mut helm = Helm::default();
        let mut frame = Frame::new();
        let begun = std::time::Instant::now();
        for n in 0..8 {
            for i in 0..60 {
                let seconds = leg(n as f64) + f64::from(i) * 0.25;
                let at = voyage.advance(seconds, 0.0);
                let pose = helm.steer(&seabed, at, seconds);
                let world = World {
                    seabed: &seabed,
                    pose,
                    t: seconds as f32,
                    slack: 0.0,
                };
                world::build(&world, &mut frame, &mut StaticCache::default());
            }
        }
        println!(
            "cpu scene build: {:.3} ms",
            begun.elapsed().as_secs_f64() * 1e3 / (8.0 * 60.0)
        );
        // Building the seabed's tiles: each vertex now carries its own shading,
        // so this is what the GPU no longer has to work out per frame.
        let mut terrain = Terrain::default();
        let mut vertices = 0usize;
        let seconds = leg(1.0);
        let at = voyage.advance(seconds, 0.0);
        let pose = helm.steer(&seabed, at, seconds);
        let world = World {
            seabed: &seabed,
            pose,
            t: seconds as f32,
            slack: 0.0,
        };
        let begun = std::time::Instant::now();
        for _ in 0..10 {
            terrain.clear();
            let _ = terrain.update(&world, |_, points| vertices += points.len());
        }
        println!(
            "cpu seabed tiles: {:.3} ms a visit ({} vertices)",
            begun.elapsed().as_secs_f64() * 1e3 / 10.0,
            vertices / 10
        );
        // What a per-instance light pass would cost: the thing the GPU's
        // per-vertex point-light loop currently does for every model vertex.
        let instances: usize = frame.solid.iter().map(Vec::len).sum::<usize>()
            + frame.glass.iter().map(Vec::len).sum::<usize>();
        let lights: Vec<_> = frame.model_lights(true).collect();
        let begun = std::time::Instant::now();
        for _ in 0..100 {
            let mut sum = 0.0f32;
            for list in frame.solid.iter().chain(frame.glass.iter()) {
                for instance in list {
                    let p = [
                        instance.rows[0][3],
                        instance.rows[1][3],
                        instance.rows[2][3],
                    ];
                    for light in lights.iter().take(4) {
                        let d = [
                            light.pos[0] - p[0],
                            light.pos[1] - p[1],
                            light.pos[2] - p[2],
                        ];
                        sum += light.colour[0]
                            / (1.0
                                + (d[0] * d[0] + d[1] * d[1] + d[2] * d[2])
                                    / (light.range * light.range));
                    }
                }
            }
            std::hint::black_box(sum);
        }
        println!(
            "cpu per-instance light ({instances} instances): {:.3} ms",
            begun.elapsed().as_secs_f64() * 1e3 / 100.0
        );
    }
}
