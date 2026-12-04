//! Inicialización de wgpu. Pide Vulkan y, si no hay, OpenGL ES (importante para gamas bajas).
//! Los límites son los "downlevel" para que corra en GPUs modestas.
//! Además dibuja una pantalla de estado: una textura RGBA (texto hecho por CPU) a pantalla completa.

use crate::camera::Camera;
use crate::frustum::{self, Cullable, Frustum};
use crate::streaming::{StreamInstance, StreamMsg, StreamModel};
use std::collections::HashMap;
use crate::math;
use crate::text;
use crate::viewer::ShowModel;
use std::sync::Arc;
use std::time::Instant;
use wgpu::util::DeviceExt;
use winit::window::Window;

const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

const MESH_SHADER: &str = r#"
// Uniforme por instancia: matriz, color de niebla (rgb), parámetros (inicio, fin, horizonte, 0).
struct FrameU { mvp: mat4x4<f32>, fog_color: vec4<f32>, fog: vec4<f32> };
@group(0) @binding(0) var<uniform> frame_u: FrameU;
struct MatU { tint: vec4<f32>, mode: vec4<f32> };
@group(1) @binding(0) var tex: texture_2d<f32>;
@group(1) @binding(1) var samp: sampler;
@group(1) @binding(2) var<uniform> matu: MatU;
struct VIn { @location(0) pos: vec3<f32>, @location(1) uv: vec2<f32>, @location(2) color: vec4<f32> };
struct VOut { @builtin(position) p: vec4<f32>, @location(0) uv: vec2<f32>, @location(1) color: vec4<f32>, @location(2) depth: f32 };
@vertex fn vs_mesh(v: VIn) -> VOut {
    var o: VOut;
    o.p = frame_u.mvp * vec4<f32>(v.pos, 1.0);
    o.uv = v.uv;
    o.color = v.color;
    o.depth = o.p.w;
    return o;
}
@fragment fn fs_mesh(in: VOut) -> @location(0) vec4<f32> {
    let t = textureSample(tex, samp, in.uv);
    // La transparencia de los vertices solo cuenta donde la textura es transparente; en texeles opacos se ignora
    // (si no, las partes de arriba de paredes con alfa de vertice bajo desaparecen).
    let va = select(1.0, in.color.a, t.a < 0.99);
    let c = vec4<f32>(t.rgb * in.color.rgb, t.a * va) * matu.tint;
    if (c.a < 0.1) { discard; }
    let f = clamp((in.depth - frame_u.fog.x) / max(frame_u.fog.y - frame_u.fog.x, 1.0), 0.0, 1.0);
    return vec4<f32>(mix(c.rgb, frame_u.fog_color.rgb, f), 1.0);
}
@fragment fn fs_decal(in: VOut) -> @location(0) vec4<f32> {
    let t = textureSample(tex, samp, in.uv);
    let va = select(1.0, in.color.a, t.a < 0.99);
    let c = vec4<f32>(t.rgb * in.color.rgb, t.a * va) * matu.tint;
    if (c.a < 0.02) { discard; }
    let f = clamp((in.depth - frame_u.fog.x) / max(frame_u.fog.y - frame_u.fog.x, 1.0), 0.0, 1.0);
    return vec4<f32>(mix(c.rgb, frame_u.fog_color.rgb, f), c.a);
}
struct SkyOut { @builtin(position) p: vec4<f32>, @location(0) ndc_y: f32 };
@vertex fn vs_sky(@builtin(vertex_index) i: u32) -> SkyOut {
    var p = array<vec2<f32>, 3>(vec2<f32>(-1.0, -1.0), vec2<f32>(3.0, -1.0), vec2<f32>(-1.0, 3.0));
    var o: SkyOut;
    o.p = vec4<f32>(p[i], 0.0, 1.0);
    o.ndc_y = p[i].y;
    return o;
}
@fragment fn fs_sky(in: SkyOut) -> @location(0) vec4<f32> {
    let t = clamp((in.ndc_y - frame_u.fog.z) * 0.8, 0.0, 1.0);
    let zenith = vec3<f32>(0.22, 0.42, 0.85);
    return vec4<f32>(mix(frame_u.fog_color.rgb, zenith, sqrt(t)), 1.0);
}
"#;

const MESH_ATTRS: [wgpu::VertexAttribute; 3] = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x2, 2 => Unorm8x4];

const SHADER: &str = r#"
@group(0) @binding(0) var t: texture_2d<f32>;
@group(0) @binding(1) var s: sampler;
struct VOut { @builtin(position) pos: vec4<f32>, @location(0) uv: vec2<f32> };
@vertex fn vs(@builtin(vertex_index) i: u32) -> VOut {
    var p = array<vec2<f32>, 3>(vec2<f32>(-1.0, -1.0), vec2<f32>(3.0, -1.0), vec2<f32>(-1.0, 3.0));
    var o: VOut;
    o.pos = vec4<f32>(p[i], 0.0, 1.0);
    o.uv = vec2<f32>((p[i].x + 1.0) * 0.5, 1.0 - (p[i].y + 1.0) * 0.5);
    return o;
}
@fragment fn fs(in: VOut) -> @location(0) vec4<f32> {
    return textureSample(t, s, in.uv);
}
"#;

struct Overlay {
    bind_group: wgpu::BindGroup,
    _texture: wgpu::Texture,
}

struct DrawBatch {
    first: u32,
    count: u32,
    bind_group: wgpu::BindGroup,
    /// Calcomanía de suelo: se dibuja aparte, mezclada con lo que hay debajo.
    decal: bool,
}

struct GpuMesh {
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    batches: Vec<DrawBatch>,
    center: [f32; 3],
    radius: f32,
    // Los recursos de los bind groups deben seguir vivos.
    _textures: Vec<wgpu::Texture>,
    _buffers: Vec<wgpu::Buffer>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewMode {
    Report,
    Model,
    Map,
}

/// Personaje animado: malla con vértices reescribibles y copia en CPU de los bytes de vértice.
struct GpuChar {
    mesh: GpuMesh,
    bytes: Vec<u8>,
}

struct GpuMapModel {
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    batches: Vec<DrawBatch>,
    bound_center: [f32; 3],
    bound_radius: f32,
    _buffers: Vec<wgpu::Buffer>,
}

struct GpuInst {
    model: i32,
    matrix: math::Mat4,
}

/// Mundo cargado por zonas: modelos y texturas compartidos, e instancias agrupadas por celda.
struct GpuWorld {
    models: HashMap<i32, GpuMapModel>,
    /// Textura, vista y bytes que ocupa en memoria de vídeo.
    images: HashMap<u32, (wgpu::Texture, wgpu::TextureView, usize)>,
    /// Imágenes con transparencia suave (se mezclan en vez de recortarse).
    soft: std::collections::HashSet<u32>,
    /// Plano de mar a nivel 0 que sigue a la cámara.
    water: GpuMapModel,
    /// Zonas de agua reales de `water.dat` (ríos, estanques, mar) a su altura.
    pools: Option<GpuMapModel>,
    cells: HashMap<(i32, i32), Vec<(GpuInst, Cullable)>>,
    /// Todas las instancias de todas las celdas, ordenadas por modelo (se rehace al cambiar las celdas).
    flat: Vec<GpuInst>,
    /// Esfera envolvente en el mundo de cada instancia de `flat`.
    cull: Vec<Cullable>,
    uniform: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    white: (wgpu::Texture, wgpu::TextureView),
}

impl GpuWorld {
    fn rebuild_flat(&mut self) {
        let mut all: Vec<(i32, math::Mat4, Cullable)> = Vec::new();
        for list in self.cells.values() {
            for (i, c) in list {
                all.push((i.model, i.matrix, *c));
            }
        }
        all.sort_by_key(|x| x.0);
        self.flat = all.iter().map(|(m, mat, _)| GpuInst { model: *m, matrix: *mat }).collect();
        self.cull = all.into_iter().map(|(_, _, c)| c).collect();
    }
}

/// Máximo de instancias que se dibujan por fotograma (tamaño del búfer de matrices).
const MAX_VISIBLE: usize = 4096;

/// Convierte una instancia del hilo de streaming en matriz y esfera envolvente en el mundo.
/// `None` si su modelo no está subido a la GPU.
fn gpu_instance(world: &GpuWorld, i: &StreamInstance) -> Option<(GpuInst, Cullable)> {
    let m = world.models.get(&i.model)?;
    let matrix = math::placement(i.pos, i.rot);
    let c = m.bound_center;
    let w = math::transform(&matrix, [c[0], c[1], c[2], 1.0]);
    let cull = Cullable { center: [w[0], w[1], w[2]], radius: m.bound_radius, max_dist: i.draw_dist, min_dist: i.min_dist };
    Some((GpuInst { model: i.model, matrix }, cull))
}

fn create_rgba_texture(device: &wgpu::Device, queue: &wgpu::Queue, w: u32, h: u32, rgba: &[u8]) -> (wgpu::Texture, wgpu::TextureView) {
    let size = wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 };
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("world-texture"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        wgpu::ImageCopyTexture { texture: &tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
        rgba,
        wgpu::ImageDataLayout { offset: 0, bytes_per_row: Some(4 * w), rows_per_image: Some(h) },
        size,
    );
    let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
    (tex, view)
}

/// Separación entre las matrices de cada instancia en el búfer uniforme (offset dinámico; 256 vale en cualquier GPU).
const INSTANCE_STRIDE: u64 = 256;

/// Tamaño útil del uniforme por fotograma: matriz (64) + color de niebla (16) + parámetros (16).
const FRAME_UNIFORM_BYTES: usize = 96;
/// Color del horizonte y de la niebla del mapa.
const HORIZON_COLOR: [f32; 3] = [0.70, 0.80, 0.92];
const FOG_START: f32 = 250.0;
const FOG_END: f32 = 1900.0;
const FAR_PLANE: f32 = 2500.0;

/// Bytes del uniforme por fotograma. `horizon` es la altura (en coordenadas de pantalla -1..1) de la línea del horizonte.
fn frame_uniform(mvp: &math::Mat4, fog_color: [f32; 3], fog_start: f32, fog_end: f32, horizon: f32) -> Vec<u8> {
    let mut f = math::to_array(mvp).to_vec();
    f.extend_from_slice(&[fog_color[0], fog_color[1], fog_color[2], 1.0, fog_start, fog_end, horizon, 0.0]);
    f32_bytes(&f)
}

fn f32_bytes(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|f| f.to_le_bytes()).collect()
}

fn make_depth(device: &wgpu::Device, w: u32, h: u32) -> wgpu::TextureView {
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some("depth"),
            size: wgpu::Extent3d { width: w.max(1), height: h.max(1), depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        })
        .create_view(&wgpu::TextureViewDescriptor::default())
}

pub struct Gpu {
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    pipeline: wgpu::RenderPipeline,
    bind_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    screen_text: Option<(Vec<String>, [u8; 3])>,
    overlay: Option<Overlay>,
    // Visor 3D
    mesh_pipeline: wgpu::RenderPipeline,
    decal_pipeline: wgpu::RenderPipeline,
    /// Mar dibujado al fondo (sin profundidad): nunca tapa el terreno que esté por debajo del nivel del agua.
    sea_pipeline: wgpu::RenderPipeline,
    sky_pipeline: wgpu::RenderPipeline,
    material_layout: wgpu::BindGroupLayout,
    mesh_sampler: wgpu::Sampler,
    frame_layout: wgpu::BindGroupLayout,
    frame_buffer: wgpu::Buffer,
    frame_bind_group: wgpu::BindGroup,
    depth_view: wgpu::TextureView,
    mesh: Option<GpuMesh>,
    /// Si el visor 3D no pudo inicializarse (error de validación de wgpu), el motivo.
    pub mesh_error: Option<String>,
    caption: Vec<String>,
    map_caption: Vec<String>,
    caption_overlay: Option<Overlay>,
    /// Controles táctiles dibujados (a media resolución) y el estado con el que se dibujaron.
    ui_overlay: Option<Overlay>,
    ui_state: Option<crate::touchui::UiState>,
    capture_pending: bool,
    /// Líneas del informe que se han desplazado hacia arriba.
    report_scroll: usize,
    capture_note: Option<String>,
    world: Option<GpuWorld>,
    character: Option<GpuChar>,
    vehicle: Option<(GpuMesh, GpuMesh)>,
    vehicle_mats: Option<[math::Mat4; 5]>,
    char_matrix: Option<math::Mat4>,
    pub mode: ViewMode,
    pub camera: Camera,
    visible: Vec<usize>,
    /// (instancias dibujadas, instancias totales) del último fotograma del mapa.
    pub map_stats: (usize, usize),
    start: Instant,
    pub backend: String,
    pub adapter_desc: String,
    /// Si la GPU acepta texturas DXT/BC directamente (informativo; hoy se decodifican por CPU).
    pub bc_supported: bool,
}

impl Gpu {
    pub fn new(window: Arc<Window>) -> Result<Self, String> {
        let size = window.inner_size();
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::VULKAN | wgpu::Backends::GL,
            ..Default::default()
        });
        let surface = instance.create_surface(window).map_err(|e| format!("superficie: {e}"))?;
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: Some(&surface),
            force_fallback_adapter: false,
        }))
        .ok_or("no hay adaptador gráfico compatible (ni Vulkan ni OpenGL ES)")?;

        let info = adapter.get_info();
        let (device, queue) = pollster::block_on(adapter.request_device(
            &wgpu::DeviceDescriptor {
                label: Some("gtasa-device"),
                required_limits: wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()),
                ..Default::default()
            },
            None,
        ))
        .map_err(|e| format!("dispositivo: {e}"))?;

        let mut config = surface
            .get_default_config(&adapter, size.width.max(1), size.height.max(1))
            .ok_or("la superficie no es compatible con el adaptador")?;
        // Formato NO sRGB: los bytes de la textura de texto se muestran tal cual.
        let caps = surface.get_capabilities(&adapter);
        if let Some(f) = caps.formats.iter().copied().find(|f| !f.is_srgb()) {
            config.format = f;
        }
        // Para poder guardar capturas de pantalla, si la superficie lo permite.
        if caps.usages.contains(wgpu::TextureUsages::COPY_SRC) {
            config.usage |= wgpu::TextureUsages::COPY_SRC;
        }
        surface.configure(&device, &config);

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("status-shader"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let bind_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("status-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("status-layout"),
            bind_group_layouts: &[&bind_layout],
            push_constant_ranges: &[],
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("status-pipeline"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: "vs",
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: "fs",
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: config.format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });

        // ---- Visor 3D ----
        let bc_supported = adapter.features().contains(wgpu::Features::TEXTURE_COMPRESSION_BC);
        // Un error de validación del visor 3D (shader, pipeline) no debe tumbar la app: se captura y se informa.
        device.push_error_scope(wgpu::ErrorFilter::Validation);
        let frame_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("frame-bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: true, min_binding_size: wgpu::BufferSize::new(FRAME_UNIFORM_BYTES as u64) },
                count: None,
            }],
        });
        let material_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("material-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                    count: None,
                },
            ],
        });
        let mesh_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("mesh-shader"),
            source: wgpu::ShaderSource::Wgsl(MESH_SHADER.into()),
        });
        let mesh_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("mesh-layout"),
            bind_group_layouts: &[&frame_layout, &material_layout],
            push_constant_ranges: &[],
        });
        let mesh_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("mesh-pipeline"),
            layout: Some(&mesh_layout),
            vertex: wgpu::VertexState {
                module: &mesh_shader,
                entry_point: "vs_mesh",
                compilation_options: Default::default(),
                buffers: &[wgpu::VertexBufferLayout {
                    array_stride: 24,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &MESH_ATTRS,
                }],
            },
            fragment: Some(wgpu::FragmentState {
                module: &mesh_shader,
                entry_point: "fs_mesh",
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState { format: config.format, blend: None, write_mask: wgpu::ColorWrites::ALL })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: true,
                depth_compare: wgpu::CompareFunction::Less,
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });
        let decal_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("decal-pipeline"),
            layout: Some(&mesh_layout),
            vertex: wgpu::VertexState {
                module: &mesh_shader,
                entry_point: "vs_mesh",
                compilation_options: Default::default(),
                buffers: &[wgpu::VertexBufferLayout {
                    array_stride: 24,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &MESH_ATTRS,
                }],
            },
            fragment: Some(wgpu::FragmentState {
                module: &mesh_shader,
                entry_point: "fs_decal",
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState { format: config.format, blend: Some(wgpu::BlendState::ALPHA_BLENDING), write_mask: wgpu::ColorWrites::ALL })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: false,
                depth_compare: wgpu::CompareFunction::LessEqual,
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState { constant: -100, slope_scale: -1.5, clamp: 0.0 },
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });
        let sea_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("sea-pipeline"),
            layout: Some(&mesh_layout),
            vertex: wgpu::VertexState {
                module: &mesh_shader,
                entry_point: "vs_mesh",
                compilation_options: Default::default(),
                buffers: &[wgpu::VertexBufferLayout {
                    array_stride: 24,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &MESH_ATTRS,
                }],
            },
            fragment: Some(wgpu::FragmentState {
                module: &mesh_shader,
                entry_point: "fs_mesh",
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState { format: config.format, blend: None, write_mask: wgpu::ColorWrites::ALL })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: false,
                depth_compare: wgpu::CompareFunction::Always,
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });
        let sky_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("sky-layout"),
            bind_group_layouts: &[&frame_layout],
            push_constant_ranges: &[],
        });
        let sky_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("sky-pipeline"),
            layout: Some(&sky_layout),
            vertex: wgpu::VertexState { module: &mesh_shader, entry_point: "vs_sky", compilation_options: Default::default(), buffers: &[] },
            fragment: Some(wgpu::FragmentState {
                module: &mesh_shader,
                entry_point: "fs_sky",
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState { format: config.format, blend: None, write_mask: wgpu::ColorWrites::ALL })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: false,
                depth_compare: wgpu::CompareFunction::Always,
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });
        let mesh_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let frame_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("frame-uniform"),
            size: FRAME_UNIFORM_BYTES as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let frame_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("frame-bg"),
            layout: &frame_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: &frame_buffer, offset: 0, size: wgpu::BufferSize::new(FRAME_UNIFORM_BYTES as u64) }),
            }],
        });
        let depth_view = make_depth(&device, config.width, config.height);
        let mesh_error = pollster::block_on(device.pop_error_scope()).map(|e| e.to_string());

        Ok(Self {
            mesh_error,
            sky_pipeline,
            mesh_pipeline,
            decal_pipeline,
            sea_pipeline,
            material_layout,
            mesh_sampler,
            frame_buffer,
            frame_bind_group,
            depth_view,
            mesh: None,
            caption: Vec::new(),
            map_caption: Vec::new(),
            caption_overlay: None,
            ui_overlay: None,
            ui_state: None,
            capture_pending: false,
            report_scroll: 0,
            capture_note: None,
            world: None,
            character: None,
            vehicle: None,
            vehicle_mats: None,
            char_matrix: None,
            mode: ViewMode::Report,
            camera: Camera::new([0.0, 0.0, 50.0], 0.0, 0.0),
            visible: Vec::new(),
            map_stats: (0, 0),
            frame_layout,
            start: Instant::now(),
            bc_supported,
            surface,
            device,
            queue,
            config,
            pipeline,
            bind_layout,
            sampler,
            screen_text: None,
            overlay: None,
            backend: format!("{:?}", info.backend),
            adapter_desc: format!("{} ({:?})", info.name, info.device_type),
        })
    }

    /// Fija el texto de la pantalla de estado (se redibuja también al cambiar de tamaño).
    pub fn set_screen_text(&mut self, lines: Vec<String>, bg: [u8; 3]) {
        self.screen_text = Some((lines, bg));
        self.rebuild_overlay();
    }

    fn make_overlay(&self, rgba: &[u8], label: &str) -> Overlay {
        self.make_overlay_sized(rgba, label, self.config.width, self.config.height)
    }

    fn make_overlay_sized(&self, rgba: &[u8], label: &str, w: u32, h: u32) -> Overlay {
        let size = wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 };
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        self.queue.write_texture(
            wgpu::ImageCopyTexture { texture: &texture, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            rgba,
            wgpu::ImageDataLayout { offset: 0, bytes_per_row: Some(4 * w), rows_per_image: Some(h) },
            size,
        );
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(label),
            layout: &self.bind_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sampler) },
            ],
        });
        Overlay { bind_group, _texture: texture }
    }

    fn rebuild_overlay(&mut self) {
        let (w, h) = (self.config.width, self.config.height);
        if let Some((lines, bg)) = &self.screen_text {
            let skip = self.report_scroll.min(lines.len().saturating_sub(1));
            let rgba = text::render(&lines[skip..], w, h, *bg, crate::screen::TEXT_FG);
            self.overlay = Some(self.make_overlay(&rgba, "status-text"));
        }
        let caption = if self.mode == ViewMode::Map { &self.map_caption } else { &self.caption };
        if !caption.is_empty() {
            let rgba = text::render_overlay(caption, w, h, crate::screen::TEXT_FG, 3);
            self.caption_overlay = Some(self.make_overlay(&rgba, "caption-text"));
        }
    }

    /// Sube el modelo a la GPU (vértices, índices, una textura por imagen y un bind group por material).
    pub fn set_model(&mut self, m: &ShowModel, caption: Vec<String>) {
        if self.mesh_error.is_some() {
            return;
        }
        self.device.push_error_scope(wgpu::ErrorFilter::Validation);
        self.upload_model(m);
        if let Some(e) = pollster::block_on(self.device.pop_error_scope()) {
            self.mesh = None;
            if self.mode == ViewMode::Model {
                self.mode = ViewMode::Report;
            }
            self.mesh_error = Some(e.to_string());
            return;
        }
        self.caption = caption;
        self.rebuild_overlay();
    }

    fn upload_model(&mut self, m: &ShowModel) {
        self.mesh = Some(self.make_mesh(m, false));
    }

    /// Sube un modelo a la GPU. Con `dynamic` los vértices se pueden reescribir cada fotograma (personaje animado).
    fn make_mesh(&self, m: &ShowModel, dynamic: bool) -> GpuMesh {
        let mut vbytes = Vec::with_capacity(m.vertices.len() * 24);
        for v in &m.vertices {
            vbytes.extend(f32_bytes(&[v.pos[0], v.pos[1], v.pos[2], v.uv[0], v.uv[1]]));
            vbytes.extend_from_slice(&v.color);
        }
        let ibytes: Vec<u8> = m.indices.iter().flat_map(|i| i.to_le_bytes()).collect();
        let vertices = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("model-vertices"),
            contents: &vbytes,
            usage: if dynamic { wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST } else { wgpu::BufferUsages::VERTEX },
        });
        let indices = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("model-indices"),
            contents: &ibytes,
            usage: wgpu::BufferUsages::INDEX,
        });

        let mut textures: Vec<wgpu::Texture> = Vec::new();
        let mut views: Vec<wgpu::TextureView> = Vec::new();
        let upload = |device: &wgpu::Device, queue: &wgpu::Queue, w: u32, h: u32, rgba: &[u8]| {
            let size = wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 };
            let tex = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("model-texture"),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            queue.write_texture(
                wgpu::ImageCopyTexture { texture: &tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                rgba,
                wgpu::ImageDataLayout { offset: 0, bytes_per_row: Some(4 * w), rows_per_image: Some(h) },
                size,
            );
            tex
        };
        for img in &m.images {
            let tex = upload(&self.device, &self.queue, img.width, img.height, &img.rgba);
            views.push(tex.create_view(&wgpu::TextureViewDescriptor::default()));
            textures.push(tex);
        }
        // Textura blanca de 1x1 para materiales sin textura.
        let white = upload(&self.device, &self.queue, 1, 1, &[255, 255, 255, 255]);
        let white_view = white.create_view(&wgpu::TextureViewDescriptor::default());
        textures.push(white);

        let mut buffers = Vec::new();
        let mut batches = Vec::new();
        for b in &m.batches {
            let soft = b.image.and_then(|i| m.images.get(i)).is_some_and(|im| crate::pixels::has_soft_alpha(&im.rgba));
            let color = f32_bytes(&[b.color[0] as f32 / 255.0, b.color[1] as f32 / 255.0, b.color[2] as f32 / 255.0, b.color[3] as f32 / 255.0, if soft { 1.0 } else { 0.0 }, 0.0, 0.0, 0.0]);
            let ubuf = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("material-color"),
                contents: &color,
                usage: wgpu::BufferUsages::UNIFORM,
            });
            let view = b.image.and_then(|i| views.get(i)).unwrap_or(&white_view);
            let bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("material-bg"),
                layout: &self.material_layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(view) },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.mesh_sampler) },
                    wgpu::BindGroupEntry { binding: 2, resource: ubuf.as_entire_binding() },
                ],
            });
            buffers.push(ubuf);
            batches.push(DrawBatch { first: b.first_index, count: b.index_count, bind_group, decal: false });
        }
        GpuMesh { vertices, indices, batches, center: m.center, radius: m.radius, _textures: textures, _buffers: buffers }
    }

    /// Sube el personaje animado (CJ). Si falla la validación de wgpu no se dibuja y se devuelve el motivo.
    pub fn set_character(&mut self, m: &ShowModel) -> Result<(), String> {
        self.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let mesh = self.make_mesh(m, true);
        if let Some(e) = pollster::block_on(self.device.pop_error_scope()) {
            self.character = None;
            return Err(e.to_string());
        }
        let mut bytes = Vec::with_capacity(m.vertices.len() * 24);
        for v in &m.vertices {
            bytes.extend(f32_bytes(&[v.pos[0], v.pos[1], v.pos[2], v.uv[0], v.uv[1]]));
            bytes.extend_from_slice(&v.color);
        }
        self.character = Some(GpuChar { mesh, bytes });
        Ok(())
    }

    /// Pone las posiciones del personaje de este fotograma y su matriz al mundo (`None` = no dibujarlo).
    pub fn update_character(&mut self, positions: &[[f32; 3]], matrix: Option<math::Mat4>) {
        self.char_matrix = matrix;
        let (Some(c), Some(_)) = (self.character.as_mut(), matrix) else { return };
        for (i, p) in positions.iter().enumerate() {
            let at = i * 24;
            if at + 12 > c.bytes.len() {
                break;
            }
            c.bytes[at..at + 12].copy_from_slice(&f32_bytes(p));
        }
        self.queue.write_buffer(&c.mesh.vertices, 0, &c.bytes);
    }

    /// Sube el coche (carrocería y una rueda que se dibuja cuatro veces).
    pub fn set_vehicle(&mut self, body: &ShowModel, wheel: &ShowModel) -> Result<(), String> {
        self.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let b = self.make_mesh(body, false);
        let w = self.make_mesh(wheel, false);
        if let Some(e) = pollster::block_on(self.device.pop_error_scope()) {
            self.vehicle = None;
            return Err(e.to_string());
        }
        self.vehicle = Some((b, w));
        Ok(())
    }

    /// Matrices al mundo de la carrocería y de las cuatro ruedas (`None` = no dibujar el coche).
    pub fn update_vehicle(&mut self, mats: Option<[math::Mat4; 5]>) {
        self.vehicle_mats = mats;
    }

    pub fn has_model(&self) -> bool {
        self.mesh.is_some()
    }

    pub fn has_map(&self) -> bool {
        self.world.as_ref().map_or(false, |w| !w.flat.is_empty())
    }

    /// (celdas, modelos, texturas, MB de texturas) cargados ahora mismo.
    pub fn world_stats(&self) -> (usize, usize, usize, f32) {
        self.world.as_ref().map_or((0, 0, 0, 0.0), |w| {
            let bytes: usize = w.images.values().map(|i| i.2).sum();
            (w.cells.len(), w.models.len(), w.images.len(), bytes as f32 / 1_048_576.0)
        })
    }

    /// Pasa a la siguiente vista disponible: informe -> modelo -> mapa -> informe.
    pub fn cycle_mode(&mut self) -> ViewMode {
        let order = [ViewMode::Report, ViewMode::Model, ViewMode::Map];
        let mut i = order.iter().position(|m| *m == self.mode).unwrap_or(0);
        for _ in 0..order.len() {
            i = (i + 1) % order.len();
            let ok = match order[i] {
                ViewMode::Report => true,
                ViewMode::Model => self.mesh.is_some(),
                ViewMode::Map => self.has_map(),
            };
            if ok {
                self.mode = order[i];
                break;
            }
        }
        self.rebuild_overlay();
        self.mode
    }

    /// Desplaza el informe `delta` líneas (positivo = hacia abajo).
    pub fn scroll_report(&mut self, delta: i32) {
        let max = self.screen_text.as_ref().map(|(l, _)| l.len().saturating_sub(1)).unwrap_or(0);
        let n = (self.report_scroll as i32 + delta).clamp(0, max as i32) as usize;
        if n != self.report_scroll {
            self.report_scroll = n;
            self.rebuild_overlay();
        }
    }

    /// Pasa a la vista de gameplay (mapa) si ya hay mapa cargado.
    pub fn show_map(&mut self) -> bool {
        if !self.has_map() {
            return false;
        }
        self.mode = ViewMode::Map;
        self.rebuild_overlay();
        true
    }

    /// Actualiza los controles táctiles dibujados; solo vuelve a dibujarlos si algo cambió.
    pub fn set_ui(&mut self, state: crate::touchui::UiState) {
        if self.ui_state.as_ref() == Some(&state) && self.ui_overlay.is_some() {
            return;
        }
        let (w, h) = (self.config.width, self.config.height);
        let (ow, oh) = ((w / 2).max(1), (h / 2).max(1));
        let rgba = crate::touchui::render(w as f32, h as f32, ow as usize, oh as usize, &state);
        self.ui_overlay = Some(self.make_overlay_sized(&rgba, "touch-ui", ow, oh));
        self.ui_state = Some(state);
    }

    /// Pide guardar la siguiente imagen dibujada (sin los botones) como PNG.
    pub fn request_capture(&mut self) {
        self.capture_pending = true;
    }

    /// Mensaje del último intento de captura (una sola vez).
    pub fn take_capture_note(&mut self) -> Option<String> {
        self.capture_note.take()
    }

    /// Texto que se ve sobre el mapa (se actualiza cada segundo con los FPS).
    pub fn set_map_caption(&mut self, lines: Vec<String>) {
        self.map_caption = lines;
        if self.mode == ViewMode::Map {
            self.rebuild_overlay();
        }
    }

    fn ensure_world(&mut self) {
        if self.world.is_some() {
            return;
        }
        let uniform = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("world-instances"),
            size: (MAX_VISIBLE as u64 + 8) * INSTANCE_STRIDE,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("world-frame-bg"),
            layout: &self.frame_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: &uniform, offset: 0, size: wgpu::BufferSize::new(FRAME_UNIFORM_BYTES as u64) }),
            }],
        });
        let white = create_rgba_texture(&self.device, &self.queue, 1, 1, &[255, 255, 255, 255]);
        let water = self.make_water(&white.1);
        self.world = Some(GpuWorld {
            water,
            pools: None,
            models: HashMap::new(),
            images: HashMap::new(),
            soft: std::collections::HashSet::new(),
            cells: HashMap::new(),
            flat: Vec::new(),
            cull: Vec::new(),
            uniform,
            bind_group,
            white,
        });
    }

    /// Aplica un mensaje del hilo de streaming (sube o libera modelos, texturas y celdas).
    pub fn apply_stream(&mut self, msg: StreamMsg) {
        if self.mesh_error.is_some() {
            return;
        }
        self.ensure_world();
        self.device.push_error_scope(wgpu::ErrorFilter::Validation);
        if let Some(mut world) = self.world.take() {
            self.apply_stream_inner(&mut world, msg);
            self.world = Some(world);
        }
        if let Some(e) = pollster::block_on(self.device.pop_error_scope()) {
            self.mesh_error = Some(e.to_string());
            self.world = None;
            if self.mode == ViewMode::Map {
                self.mode = ViewMode::Report;
                self.rebuild_overlay();
            }
        }
    }

    fn apply_stream_inner(&mut self, world: &mut GpuWorld, msg: StreamMsg) {
        match msg {
            StreamMsg::AddImages(list) => {
                for (id, im) in list {
                    let (t, v) = create_rgba_texture(&self.device, &self.queue, im.width, im.height, &im.rgba);
                    if crate::pixels::is_dark_decal(&im.rgba) {
                        world.soft.insert(id);
                    }
                    world.images.insert(id, (t, v, im.rgba.len()));
                }
            }
            StreamMsg::AddModels(list) => {
                for (id, m) in list {
                    let gm = self.upload_stream_model(world, &m);
                    world.models.insert(id, gm);
                }
            }
            StreamMsg::AddCell { cell, instances } => {
                let first_content = world.flat.is_empty() && !instances.is_empty();
                let z_sum: f32 = instances.iter().map(|i| i.pos[2]).sum();
                let n = instances.len().max(1) as f32;
                let list: Vec<(GpuInst, Cullable)> = instances.iter().filter_map(|i: &StreamInstance| gpu_instance(world, i)).collect();
                world.cells.insert(cell, list);
                world.rebuild_flat();
                if first_content {
                    // La primera vez, sube la cámara por encima del terreno recién cargado.
                    self.camera.pos[2] = z_sum / n + 25.0;
                }
            }
            StreamMsg::RemoveCell(cell) => {
                world.cells.remove(&cell);
                world.rebuild_flat();
            }
            StreamMsg::RemoveModels(ids) => {
                for id in ids {
                    world.models.remove(&id);
                }
            }
            StreamMsg::RemoveImages(ids) => {
                for id in ids {
                    world.images.remove(&id);
                }
            }
            StreamMsg::Failed(_) | StreamMsg::Debug(_) | StreamMsg::Stats(_) | StreamMsg::AddCollision(_) => {}
        }
    }

    /// Plano de mar de 6 km de lado, azul, sin textura (usa la blanca de 1x1).
    fn make_water(&self, white_view: &wgpu::TextureView) -> GpuMapModel {
        const R: f32 = 3000.0;
        let verts = [[-R, -R, 0.0], [R, -R, 0.0], [R, R, 0.0], [-R, R, 0.0]];
        self.water_model(white_view, &verts, &[0u32, 1, 2, 0, 2, 3], [0.10, 0.30, 0.48], R)
    }

    /// Sube las zonas de agua de `water.dat` (triángulos sueltos en el mundo).
    pub fn set_water_zones(&mut self, tris: &[[f32; 3]]) {
        if tris.is_empty() {
            return;
        }
        self.ensure_world();
        let Some(world) = self.world.as_ref() else { return };
        let idx: Vec<u32> = (0..tris.len() as u32).collect();
        let m = self.water_model(&world.white.1, tris, &idx, [0.14, 0.36, 0.54], 4000.0);
        if let Some(w) = self.world.as_mut() {
            w.pools = Some(m);
        }
    }

    fn water_model(&self, white_view: &wgpu::TextureView, verts: &[[f32; 3]], idx: &[u32], rgb: [f32; 3], radius: f32) -> GpuMapModel {
        let mut vbytes = Vec::new();
        for v in verts {
            vbytes.extend(f32_bytes(&[v[0], v[1], v[2], 0.0, 0.0]));
            vbytes.extend_from_slice(&[255, 255, 255, 255]);
        }
        let ibytes: Vec<u8> = idx.iter().flat_map(|i| i.to_le_bytes()).collect();
        let vertices = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("water-vertices"),
            contents: &vbytes,
            usage: wgpu::BufferUsages::VERTEX,
        });
        let indices = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("water-indices"),
            contents: &ibytes,
            usage: wgpu::BufferUsages::INDEX,
        });
        let color = f32_bytes(&[rgb[0], rgb[1], rgb[2], 1.0, 0.0, 0.0, 0.0, 0.0]);
        let ubuf = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("water-color"),
            contents: &color,
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("water-bg"),
            layout: &self.material_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(white_view) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.mesh_sampler) },
                wgpu::BindGroupEntry { binding: 2, resource: ubuf.as_entire_binding() },
            ],
        });
        GpuMapModel {
            vertices,
            indices,
            batches: vec![DrawBatch { first: 0, count: idx.len() as u32, bind_group, decal: false }],
            bound_center: [0.0; 3],
            bound_radius: radius,
            _buffers: vec![ubuf],
        }
    }

    fn upload_stream_model(&self, world: &GpuWorld, m: &StreamModel) -> GpuMapModel {
        let mut vbytes = Vec::with_capacity(m.vertices.len() * 24);
        for v in &m.vertices {
            vbytes.extend(f32_bytes(&[v.pos[0], v.pos[1], v.pos[2], v.uv[0], v.uv[1]]));
            vbytes.extend_from_slice(&v.color);
        }
        let ibytes: Vec<u8> = m.indices.iter().flat_map(|i| i.to_le_bytes()).collect();
        let vertices = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("world-vertices"),
            contents: &vbytes,
            usage: wgpu::BufferUsages::VERTEX,
        });
        let indices = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("world-indices"),
            contents: &ibytes,
            usage: wgpu::BufferUsages::INDEX,
        });
        let mut buffers = Vec::new();
        let mut batches = Vec::new();
        for b in &m.batches {
            let soft = b.image.is_some_and(|i| world.soft.contains(&(i as u32)));
            let color = f32_bytes(&[b.color[0] as f32 / 255.0, b.color[1] as f32 / 255.0, b.color[2] as f32 / 255.0, b.color[3] as f32 / 255.0, if soft { 1.0 } else { 0.0 }, 0.0, 0.0, 0.0]);
            let ubuf = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("world-material-color"),
                contents: &color,
                usage: wgpu::BufferUsages::UNIFORM,
            });
            let view = b.image.and_then(|i| world.images.get(&(i as u32))).map(|t| &t.1).unwrap_or(&world.white.1);
            let bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("world-material-bg"),
                layout: &self.material_layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(view) },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.mesh_sampler) },
                    wgpu::BindGroupEntry { binding: 2, resource: ubuf.as_entire_binding() },
                ],
            });
            buffers.push(ubuf);
            batches.push(DrawBatch { first: b.first_index, count: b.index_count, bind_group, decal: soft });
        }
        GpuMapModel { vertices, indices, batches, bound_center: m.bound_center, bound_radius: m.bound_radius, _buffers: buffers }
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }
        self.config.width = width;
        self.config.height = height;
        self.surface.configure(&self.device, &self.config);
        self.depth_view = make_depth(&self.device, width, height);
        self.rebuild_overlay();
    }

    /// Lee la captura de la GPU y la guarda como PNG. Devuelve el mensaje que se enseña al usuario.
    fn save_capture(&self, buffer: &wgpu::Buffer, padded: u32) -> String {
        let (w, h) = (self.config.width as usize, self.config.height as usize);
        let slice = buffer.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        self.device.poll(wgpu::Maintain::Wait);
        if !matches!(rx.recv(), Ok(Ok(()))) {
            return "NO SE PUDO LEER LA CAPTURA".to_string();
        }
        let data = slice.get_mapped_range();
        let bgra = matches!(self.config.format, wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb);
        let mut rgba = Vec::with_capacity(w * h * 4);
        for y in 0..h {
            let row = &data[y * padded as usize..y * padded as usize + w * 4];
            for p in row.chunks_exact(4) {
                if bgra {
                    rgba.extend_from_slice(&[p[2], p[1], p[0], 255]);
                } else {
                    rgba.extend_from_slice(&[p[0], p[1], p[2], 255]);
                }
            }
        }
        drop(data);
        buffer.unmap();
        let png = crate::png::encode_rgba(&rgba, w as u32, h as u32);
        let dir = "/storage/emulated/0/GTASA-engine-logs/capturas";
        let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let name = format!("captura-{secs}.png");
        let _ = std::fs::create_dir_all(dir);
        match std::fs::write(format!("{dir}/{name}"), png) {
            Ok(()) => format!("CAPTURA GUARDADA: GTASA-ENGINE-LOGS/CAPTURAS/{}", name.to_ascii_uppercase()),
            Err(e) => format!("NO SE PUDO GUARDAR LA CAPTURA: {e}"),
        }
    }

    pub fn render(&mut self) -> Result<(), String> {
        let frame = match self.surface.get_current_texture() {
            Ok(f) => f,
            Err(wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) => {
                self.surface.configure(&self.device, &self.config);
                return Ok(());
            }
            Err(wgpu::SurfaceError::Timeout) => return Ok(()),
            Err(e) => return Err(format!("{e}")),
        };
        let view = frame.texture.create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("frame") });

        let capture = std::mem::take(&mut self.capture_pending);
        let can_capture = capture && self.config.usage.contains(wgpu::TextureUsages::COPY_SRC);
        if capture && !can_capture {
            self.capture_note = Some("ESTE MOVIL NO PERMITE CAPTURAR DESDE EL MOTOR".to_string());
        }
        let draw_model = self.mode == ViewMode::Model && self.mesh.is_some();
        let draw_map = self.mode == ViewMode::Map && self.has_map();
        if draw_map {
            if let Some(world) = &self.world {
                let aspect = self.config.width as f32 / self.config.height.max(1) as f32;
                let fovy = 0.9f32;
                let vp = math::mul(&math::perspective(fovy, aspect, 1.0, FAR_PLANE), &self.camera.view());
                // Altura de la línea del horizonte en pantalla (mirar hacia arriba la baja).
                let horizon = (-self.camera.pitch.tan() / (fovy * 0.5).tan()).clamp(-6.0, 6.0);
                // Solo se dibuja lo que está dentro de la pantalla y a menos de su distancia de dibujo.
                frustum::cull(&world.cull, self.camera.pos, &Frustum::from_view_proj(&vp), &mut self.visible);
                self.visible.truncate(MAX_VISIBLE);
                self.map_stats = (self.visible.len(), world.flat.len());
                let mut bytes = vec![0u8; self.visible.len().max(1) * INSTANCE_STRIDE as usize];
                for (j, &k) in self.visible.iter().enumerate() {
                    let mvp = math::mul(&vp, &world.flat[k].matrix);
                    let at = j * INSTANCE_STRIDE as usize;
                    bytes[at..at + FRAME_UNIFORM_BYTES].copy_from_slice(&frame_uniform(&mvp, HORIZON_COLOR, FOG_START, FOG_END, horizon));
                }
                self.queue.write_buffer(&world.uniform, 0, &bytes);
                let sea = math::mul(&vp, &math::translation(self.camera.pos[0], self.camera.pos[1], 0.0));
                self.queue.write_buffer(
                    &world.uniform,
                    MAX_VISIBLE as u64 * INSTANCE_STRIDE,
                    &frame_uniform(&sea, HORIZON_COLOR, FOG_START, FOG_END, horizon),
                );
                self.queue.write_buffer(&world.uniform, (MAX_VISIBLE as u64 + 7) * INSTANCE_STRIDE, &frame_uniform(&vp, HORIZON_COLOR, FOG_START, FOG_END, horizon));
                if let Some(cm) = self.char_matrix {
                    let mvp = math::mul(&vp, &cm);
                    self.queue.write_buffer(&world.uniform, (MAX_VISIBLE as u64 + 1) * INSTANCE_STRIDE, &frame_uniform(&mvp, HORIZON_COLOR, FOG_START, FOG_END, horizon));
                }
                if let Some(ms) = self.vehicle_mats {
                    for (i, m) in ms.iter().enumerate() {
                        let mvp = math::mul(&vp, m);
                        self.queue.write_buffer(&world.uniform, (MAX_VISIBLE as u64 + 2 + i as u64) * INSTANCE_STRIDE, &frame_uniform(&mvp, HORIZON_COLOR, FOG_START, FOG_END, horizon));
                    }
                }
                // El cielo se dibuja con su propio uniforme (solo usa color de niebla y horizonte).
                self.queue.write_buffer(&self.frame_buffer, 0, &frame_uniform(&math::IDENTITY, HORIZON_COLOR, FOG_START, FOG_END, horizon));
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("map-pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &view,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color { r: 0.70, g: 0.80, b: 0.92, a: 1.0 }),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &self.depth_view,
                        depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
                        stencil_ops: None,
                    }),
                    timestamp_writes: None,
                    occlusion_query_set: None,
                });
                pass.set_pipeline(&self.sky_pipeline);
                pass.set_bind_group(0, &self.frame_bind_group, &[0]);
                pass.draw(0..3, 0..1);
                pass.set_pipeline(&self.sea_pipeline);
                // Mar: un plano enorme a nivel 0 centrado bajo la cámara, como fondo.
                pass.set_bind_group(0, &world.bind_group, &[(MAX_VISIBLE as u64 * INSTANCE_STRIDE) as u32]);
                pass.set_vertex_buffer(0, world.water.vertices.slice(..));
                pass.set_index_buffer(world.water.indices.slice(..), wgpu::IndexFormat::Uint32);
                for b in &world.water.batches {
                    pass.set_bind_group(1, &b.bind_group, &[]);
                    pass.draw_indexed(b.first..b.first + b.count, 0, 0..1);
                }
                pass.set_pipeline(&self.mesh_pipeline);
                if let Some(p) = &world.pools {
                    pass.set_bind_group(0, &world.bind_group, &[((MAX_VISIBLE as u64 + 7) * INSTANCE_STRIDE) as u32]);
                    pass.set_vertex_buffer(0, p.vertices.slice(..));
                    pass.set_index_buffer(p.indices.slice(..), wgpu::IndexFormat::Uint32);
                    for b in &p.batches {
                        pass.set_bind_group(1, &b.bind_group, &[]);
                        pass.draw_indexed(b.first..b.first + b.count, 0, 0..1);
                    }
                }
                let mut current = i32::MIN;
                if let (Some(c), Some(_)) = (&self.character, self.char_matrix) {
                    pass.set_bind_group(0, &world.bind_group, &[((MAX_VISIBLE as u64 + 1) * INSTANCE_STRIDE) as u32]);
                    pass.set_vertex_buffer(0, c.mesh.vertices.slice(..));
                    pass.set_index_buffer(c.mesh.indices.slice(..), wgpu::IndexFormat::Uint32);
                    for b in &c.mesh.batches {
                        pass.set_bind_group(1, &b.bind_group, &[]);
                        pass.draw_indexed(b.first..b.first + b.count, 0, 0..1);
                    }
                }
                if let (Some((body, wheel)), Some(_)) = (&self.vehicle, self.vehicle_mats) {
                    for i in 0..5usize {
                        let m = if i == 0 { body } else { wheel };
                        pass.set_bind_group(0, &world.bind_group, &[((MAX_VISIBLE as u64 + 2 + i as u64) * INSTANCE_STRIDE) as u32]);
                        pass.set_vertex_buffer(0, m.vertices.slice(..));
                        pass.set_index_buffer(m.indices.slice(..), wgpu::IndexFormat::Uint32);
                        for b in &m.batches {
                            pass.set_bind_group(1, &b.bind_group, &[]);
                            pass.draw_indexed(b.first..b.first + b.count, 0, 0..1);
                        }
                    }
                }
                for (j, &k) in self.visible.iter().enumerate() {
                    let id = world.flat[k].model;
                    let Some(model) = world.models.get(&id) else { continue };
                    if id != current {
                        pass.set_vertex_buffer(0, model.vertices.slice(..));
                        pass.set_index_buffer(model.indices.slice(..), wgpu::IndexFormat::Uint32);
                        current = id;
                    }
                    pass.set_bind_group(0, &world.bind_group, &[(j as u64 * INSTANCE_STRIDE) as u32]);
                    for b in model.batches.iter().filter(|b| !b.decal) {
                        pass.set_bind_group(1, &b.bind_group, &[]);
                        pass.draw_indexed(b.first..b.first + b.count, 0, 0..1);
                    }
                }
                // Calcomanías de suelo (manchas oscuras): mezcladas con el suelo, después de todo lo opaco.
                pass.set_pipeline(&self.decal_pipeline);
                current = i32::MIN;
                for (j, &k) in self.visible.iter().enumerate() {
                    let id = world.flat[k].model;
                    let Some(model) = world.models.get(&id) else { continue };
                    if !model.batches.iter().any(|b| b.decal) {
                        continue;
                    }
                    if id != current {
                        pass.set_vertex_buffer(0, model.vertices.slice(..));
                        pass.set_index_buffer(model.indices.slice(..), wgpu::IndexFormat::Uint32);
                        current = id;
                    }
                    pass.set_bind_group(0, &world.bind_group, &[(j as u64 * INSTANCE_STRIDE) as u32]);
                    for b in model.batches.iter().filter(|b| b.decal) {
                        pass.set_bind_group(1, &b.bind_group, &[]);
                        pass.draw_indexed(b.first..b.first + b.count, 0, 0..1);
                    }
                }
            }
        }
        if draw_model {
            if let Some(m) = &self.mesh {
                let t = self.start.elapsed().as_secs_f32();
                let aspect = self.config.width as f32 / self.config.height.max(1) as f32;
                let dist = m.radius * 2.6;
                let proj = math::perspective(0.8, aspect, dist * 0.05, dist * 8.0);
                let cam = math::look_at([0.0, -dist, dist * 0.45], [0.0, 0.0, 0.0], [0.0, 0.0, 1.0]);
                let model = math::mul(&math::rotation_z(t * 0.6), &math::translation(-m.center[0], -m.center[1], -m.center[2]));
                let mvp = math::mul(&math::mul(&proj, &cam), &model);
                self.queue.write_buffer(&self.frame_buffer, 0, &frame_uniform(&mvp, [0.0; 3], 1.0e9, 2.0e9, -10.0));
            }
            if let Some(m) = &self.mesh {
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("model-pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &view,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color { r: 0.05, g: 0.07, b: 0.12, a: 1.0 }),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &self.depth_view,
                        depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
                        stencil_ops: None,
                    }),
                    timestamp_writes: None,
                    occlusion_query_set: None,
                });
                pass.set_pipeline(&self.mesh_pipeline);
                pass.set_bind_group(0, &self.frame_bind_group, &[0]);
                pass.set_vertex_buffer(0, m.vertices.slice(..));
                pass.set_index_buffer(m.indices.slice(..), wgpu::IndexFormat::Uint32);
                for b in &m.batches {
                    pass.set_bind_group(1, &b.bind_group, &[]);
                    pass.draw_indexed(b.first..b.first + b.count, 0, 0..1);
                }
            }
        }
        {
            let drew_3d = draw_model || draw_map;
            let overlay = if drew_3d { self.caption_overlay.as_ref() } else { self.overlay.as_ref() };
            let load = if drew_3d { wgpu::LoadOp::Load } else { wgpu::LoadOp::Clear(wgpu::Color::BLACK) };
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("overlay-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations { load, store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            if let Some(o) = overlay {
                pass.set_pipeline(&self.pipeline);
                pass.set_bind_group(0, &o.bind_group, &[]);
                pass.draw(0..3, 0..1);
            }
            // Botones táctiles encima de todo (no salen en las capturas).
            if !can_capture {
                if let Some(u) = self.ui_overlay.as_ref() {
                    pass.set_pipeline(&self.pipeline);
                    pass.set_bind_group(0, &u.bind_group, &[]);
                    pass.draw(0..3, 0..1);
                }
            }
        }
        let readback = if can_capture {
            let (w, h) = (self.config.width, self.config.height);
            let padded = (w * 4).div_ceil(256) * 256;
            let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("capture"),
                size: padded as u64 * h as u64,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            encoder.copy_texture_to_buffer(
                wgpu::ImageCopyTexture { texture: &frame.texture, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                wgpu::ImageCopyBuffer { buffer: &buffer, layout: wgpu::ImageDataLayout { offset: 0, bytes_per_row: Some(padded), rows_per_image: Some(h) } },
                wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            );
            Some((buffer, padded))
        } else {
            None
        };
        self.queue.submit(Some(encoder.finish()));
        if let Some((buffer, padded)) = readback {
            self.capture_note = Some(self.save_capture(&buffer, padded));
        }
        frame.present();
        Ok(())
    }
}
