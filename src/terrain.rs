//! Terrain generation: blends grass + dirt textures and composites meadow props.
//!
//! The terrain base is produced by blending a grass texture with a dirt texture
//! using smooth value noise, then desaturating the result — matching 0 A.D.'s
//! multi-texture terrain painting where grassy areas blend into earth patches.
//!
//! Props (bushes, grass tufts, flowers) are pre-rendered isometric sprites with
//! matching shadow-catcher shadows from the same Blender pipeline as units and
//! buildings.  At startup a seeded PRNG scatters them using the same algorithm
//! as 0 A.D.'s random map generator: uniform-random group centers with
//! rejection-based constraint checking, micro-clustering within each group,
//! and multi-pass layering at different densities.

use image::{imageops, RgbaImage};
use rand::rngs::StdRng;
use rand::{Rng, SeedableRng};
use std::f32::consts::TAU;

// ── Constants ────────────────────────────────────────────────────────────────

/// Output terrain size in pixels (square).
const TERRAIN_SIZE: u32 = 1024;

/// Deterministic seed for reproducible terrain.
const MAP_SEED: u64 = 42;

/// Radius (px from center) where no props are placed — settlement zone.
const SETTLEMENT_EXCLUSION_RADIUS: f32 = 130.0;

/// Props aren't placed within this margin of the terrain edge.
const EDGE_MARGIN: u32 = 30;

/// Default inter-group avoidance distance (px).  Each PropLayer can override.
const DEFAULT_AVOIDANCE: f32 = 40.0;

/// Max placement attempts per group = group_count * RETRY_FACTOR.
/// Generous budget (matching 0 A.D.'s retryFactor = 50).
const RETRY_FACTOR: u32 = 50;

/// Max attempts per entity within a cluster before the group fails.
const CLUSTER_RETRIES: u32 = 20;

// ── Terrain blending ─────────────────────────────────────────────────────────

/// Grid resolution for the blend noise field (NxN random values, bilinearly
/// interpolated to TERRAIN_SIZE).  8 = ~128px patches, organic feel.
const NOISE_GRID_SIZE: u32 = 8;

/// Second noise octave at higher frequency for finer detail.
const NOISE_GRID_SIZE_DETAIL: u32 = 24;

/// Weight of the detail octave relative to the base octave.
const DETAIL_OCTAVE_WEIGHT: f32 = 0.3;

/// Grass weight range: min (more dirt) to max (more grass).
/// 0 A.D.'s temperate terrain is roughly 50-70% grass.
const GRASS_WEIGHT_MIN: f32 = 0.35;
const GRASS_WEIGHT_MAX: f32 = 0.75;

/// Global desaturation factor (0.0 = greyscale, 1.0 = full color).
/// 0 A.D. terrain is noticeably more muted than raw textures.
const SATURATION: f32 = 0.7;

// ── Prop layers ──────────────────────────────────────────────────────────────

/// A scatter layer — one prop type with its density and clustering params.
/// Follows 0 A.D.'s `SimpleGroup` / `SimpleObject` structure.
struct PropLayer {
    sprite: &'static [u8],
    shadow: &'static [u8],
    /// Display size range (px) for individual entities.
    min_size: u32,
    max_size: u32,
    /// Number of groups to place.
    group_count: u32,
    /// Entities per group (min, max).
    entities_per_group: (u32, u32),
    /// Cluster radius (px): how far entities scatter from the group center.
    cluster_radius: f32,
    /// Min distance (px) between this layer's group centers and all others.
    avoidance: f32,
}

/// Temperate bush — the main isolated bush, sparse.
const BUSH_TEMPE: PropLayer = PropLayer {
    sprite: include_bytes!("../assets/prop_bush_tempe.png"),
    shadow: include_bytes!("../assets/prop_bush_tempe_shadow.png"),
    min_size: 36,
    max_size: 54,
    group_count: 7,
    entities_per_group: (1, 2),
    cluster_radius: 14.0,
    avoidance: 65.0,
};

/// Mediterranean bush — slightly different shade, very few.
const BUSH_MEDIT: PropLayer = PropLayer {
    sprite: include_bytes!("../assets/prop_bush_medit.png"),
    shadow: include_bytes!("../assets/prop_bush_medit_shadow.png"),
    min_size: 30,
    max_size: 46,
    group_count: 5,
    entities_per_group: (1, 2),
    cluster_radius: 12.0,
    avoidance: 65.0,
};

/// Generic bush — larger, used as focal points.
const BUSH_GENERIC: PropLayer = PropLayer {
    sprite: include_bytes!("../assets/prop_bush_generic.png"),
    shadow: include_bytes!("../assets/prop_bush_generic_shadow.png"),
    min_size: 40,
    max_size: 60,
    group_count: 3,
    entities_per_group: (1, 1),
    cluster_radius: 0.0,
    avoidance: 90.0,
};

/// Grass tufts — subtle ground detail scattered loosely.
const GRASS_TUFT: PropLayer = PropLayer {
    sprite: include_bytes!("../assets/prop_grass_tuft.png"),
    shadow: include_bytes!("../assets/prop_grass_tuft_shadow.png"),
    min_size: 18,
    max_size: 28,
    group_count: 12,
    entities_per_group: (2, 3),
    cluster_radius: 16.0,
    avoidance: 30.0,
};

/// Flowers — color accent (blue on green stands out well).
const FLOWERS: PropLayer = PropLayer {
    sprite: include_bytes!("../assets/prop_flower.png"),
    shadow: include_bytes!("../assets/prop_flower_shadow.png"),
    min_size: 20,
    max_size: 30,
    group_count: 5,
    entities_per_group: (1, 2),
    cluster_radius: 10.0,
    avoidance: 70.0,
};

/// All layers, ordered by visual weight (larger/sparser first, then detail).
const LAYERS: &[&PropLayer] = &[
    &BUSH_GENERIC,
    &BUSH_TEMPE,
    &BUSH_MEDIT,
    &GRASS_TUFT,
    &FLOWERS,
];

// ── Placement ────────────────────────────────────────────────────────────────

/// A single entity stamp with its layer index and position.
struct Stamp {
    layer_idx: usize,
    x: i64,
    y: i64,
    size: u32,
}

/// Generate the composited terrain and return it as an Iced image handle.
///
/// Each layer's sprite and shadow are decoded once, then stamped at multiple
/// positions.  All stamps are sorted by Y (painter's algorithm) so foreground
/// props correctly overlap background ones.
pub fn generate() -> iced::widget::image::Handle {
    let mut rng = StdRng::seed_from_u64(MAP_SEED);

    // ── Blend grass + dirt textures ──────────────────────────────────────
    let grass = load_texture(include_bytes!("../assets/terrain_meadow.jpg"));
    let dirt = load_texture(include_bytes!("../assets/terrain_dirt.jpg"));

    // Two octaves of smooth value noise for organic blend weights.
    let noise_base = generate_noise_grid(&mut rng, NOISE_GRID_SIZE);
    let noise_detail = generate_noise_grid(&mut rng, NOISE_GRID_SIZE_DETAIL);

    let mut canvas = RgbaImage::new(TERRAIN_SIZE, TERRAIN_SIZE);
    for y in 0..TERRAIN_SIZE {
        for x in 0..TERRAIN_SIZE {
            let nx = x as f32 / TERRAIN_SIZE as f32;
            let ny = y as f32 / TERRAIN_SIZE as f32;

            // Blend two noise octaves for richer variation.
            let n_base = sample_noise(&noise_base, nx, ny, NOISE_GRID_SIZE);
            let n_detail = sample_noise(&noise_detail, nx, ny, NOISE_GRID_SIZE_DETAIL);
            let n = n_base * (1.0 - DETAIL_OCTAVE_WEIGHT) + n_detail * DETAIL_OCTAVE_WEIGHT;

            // Map noise [0,1] → grass weight [min,max].
            let grass_w = GRASS_WEIGHT_MIN + n * (GRASS_WEIGHT_MAX - GRASS_WEIGHT_MIN);
            let dirt_w = 1.0 - grass_w;

            let gp = grass.get_pixel(x, y).0;
            let dp = dirt.get_pixel(x, y).0;

            // Linear blend, then desaturate.
            let blended = [
                (gp[0] as f32 * grass_w + dp[0] as f32 * dirt_w) as u8,
                (gp[1] as f32 * grass_w + dp[1] as f32 * dirt_w) as u8,
                (gp[2] as f32 * grass_w + dp[2] as f32 * dirt_w) as u8,
                255,
            ];
            canvas.put_pixel(x, y, image::Rgba(desaturate(blended, SATURATION)));
        }
    }
    let center = TERRAIN_SIZE as f32 / 2.0;

    // Track all placed group centers for inter-layer avoidance.
    let mut group_centers: Vec<(f32, f32)> = Vec::new();
    let mut all_stamps: Vec<Stamp> = Vec::new();

    for (layer_idx, layer) in LAYERS.iter().enumerate() {
        let stamps = scatter_layer(&mut rng, layer, layer_idx, center, &group_centers);
        // Record group centers (the first entity in each group approximates
        // the center — close enough for avoidance).
        for s in &stamps {
            group_centers.push((s.x as f32 + s.size as f32 / 2.0, s.y as f32 + s.size as f32 / 2.0));
        }
        all_stamps.extend(stamps);
    }

    // Sort by Y for correct isometric depth ordering (back → front).
    all_stamps.sort_by(|a, b| a.y.cmp(&b.y));

    // Decode each layer's images once.
    let decoded: Vec<(RgbaImage, RgbaImage)> = LAYERS
        .iter()
        .map(|layer| {
            let sprite = image::load_from_memory(layer.sprite)
                .expect("failed to decode prop sprite")
                .to_rgba8();
            let shadow = image::load_from_memory(layer.shadow)
                .expect("failed to decode prop shadow")
                .to_rgba8();
            (sprite, shadow)
        })
        .collect();

    // Stamp each entity: shadow first, then sprite (matches our
    // stack![shadow, sprite] convention).
    for stamp in &all_stamps {
        let (ref sprite, ref shadow) = decoded[stamp.layer_idx];

        let shadow_resized =
            imageops::resize(shadow, stamp.size, stamp.size, imageops::FilterType::Triangle);
        let sprite_resized =
            imageops::resize(sprite, stamp.size, stamp.size, imageops::FilterType::Triangle);

        imageops::overlay(&mut canvas, &shadow_resized, stamp.x, stamp.y);
        imageops::overlay(&mut canvas, &sprite_resized, stamp.x, stamp.y);
    }

    let pixels = canvas.into_raw();
    iced::widget::image::Handle::from_rgba(TERRAIN_SIZE, TERRAIN_SIZE, pixels)
}

/// Scatter one prop layer using 0 A.D.'s algorithm:
/// 1. Pick uniform-random group center
/// 2. Check constraints (settlement zone, edge, inter-group avoidance)
/// 3. Place micro-cluster of 1–N entities around the center
/// 4. Repeat with generous retry budget
fn scatter_layer(
    rng: &mut StdRng,
    layer: &PropLayer,
    layer_idx: usize,
    center: f32,
    existing_centers: &[(f32, f32)],
) -> Vec<Stamp> {
    let mut stamps: Vec<Stamp> = Vec::new();
    let mut local_centers: Vec<(f32, f32)> = Vec::new();
    let max_failures = layer.group_count * RETRY_FACTOR;
    let mut placed: u32 = 0;
    let mut failures: u32 = 0;

    let avoidance = if layer.avoidance > 0.0 {
        layer.avoidance
    } else {
        DEFAULT_AVOIDANCE
    };

    while placed < layer.group_count && failures < max_failures {
        // Step 1: Uniform-random group center.
        let gx = rng.random_range(EDGE_MARGIN as f32..(TERRAIN_SIZE - EDGE_MARGIN) as f32);
        let gy = rng.random_range(EDGE_MARGIN as f32..(TERRAIN_SIZE - EDGE_MARGIN) as f32);

        // Step 2: Settlement exclusion.
        let dx = gx - center;
        let dy = gy - center;
        if (dx * dx + dy * dy).sqrt() < SETTLEMENT_EXCLUSION_RADIUS {
            failures += 1;
            continue;
        }

        // Step 3: Inter-group avoidance (hard-core point process).
        let too_close = existing_centers
            .iter()
            .chain(local_centers.iter())
            .any(|(ex, ey)| {
                let d = ((gx - ex).powi(2) + (gy - ey).powi(2)).sqrt();
                d < avoidance
            });
        if too_close {
            failures += 1;
            continue;
        }

        // Step 4: Micro-cluster — place N entities around the group center.
        let entity_count =
            rng.random_range(layer.entities_per_group.0..=layer.entities_per_group.1);
        let mut group_stamps: Vec<Stamp> = Vec::new();
        let mut group_ok = true;

        for _ in 0..entity_count {
            let mut entity_placed = false;
            for _ in 0..CLUSTER_RETRIES {
                // Random offset from group center within cluster_radius.
                let dist = if layer.cluster_radius > 0.0 {
                    rng.random_range(0.0..layer.cluster_radius)
                } else {
                    0.0
                };
                let angle = rng.random_range(0.0..TAU);
                let ex = gx + dist * angle.cos();
                let ey = gy + dist * angle.sin();

                let size = rng.random_range(layer.min_size..=layer.max_size);

                // Bounds check.
                let ix = (ex - size as f32 / 2.0).round() as i64;
                let iy = (ey - size as f32 / 2.0).round() as i64;
                if ix < 0
                    || iy < 0
                    || (ix + size as i64) > TERRAIN_SIZE as i64
                    || (iy + size as i64) > TERRAIN_SIZE as i64
                {
                    continue;
                }

                group_stamps.push(Stamp {
                    layer_idx,
                    x: ix,
                    y: iy,
                    size,
                });
                entity_placed = true;
                break;
            }
            if !entity_placed {
                group_ok = false;
                break;
            }
        }

        if group_ok && !group_stamps.is_empty() {
            local_centers.push((gx, gy));
            stamps.extend(group_stamps);
            placed += 1;
        } else {
            failures += 1;
        }
    }

    stamps
}

// ── Terrain blending helpers ─────────────────────────────────────────────────

/// Load a terrain texture and ensure it's TERRAIN_SIZE × TERRAIN_SIZE RGBA.
fn load_texture(bytes: &[u8]) -> RgbaImage {
    let img = image::load_from_memory(bytes)
        .expect("failed to decode terrain texture")
        .to_rgba8();
    if img.width() == TERRAIN_SIZE && img.height() == TERRAIN_SIZE {
        img
    } else {
        imageops::resize(&img, TERRAIN_SIZE, TERRAIN_SIZE, imageops::FilterType::Lanczos3)
    }
}

/// Generate a grid_size × grid_size grid of random values in [0, 1].
fn generate_noise_grid(rng: &mut StdRng, grid_size: u32) -> Vec<f32> {
    let n = (grid_size + 1) * (grid_size + 1);
    (0..n).map(|_| rng.random_range(0.0..1.0_f32)).collect()
}

/// Sample the noise grid at normalised coordinates (0..1, 0..1) using
/// bilinear interpolation for smooth patches.
fn sample_noise(grid: &[f32], nx: f32, ny: f32, grid_size: u32) -> f32 {
    let fx = nx * grid_size as f32;
    let fy = ny * grid_size as f32;

    let ix = (fx as u32).min(grid_size - 1);
    let iy = (fy as u32).min(grid_size - 1);
    let frac_x = fx - ix as f32;
    let frac_y = fy - iy as f32;

    // Smoothstep for less blocky interpolation.
    let sx = frac_x * frac_x * (3.0 - 2.0 * frac_x);
    let sy = frac_y * frac_y * (3.0 - 2.0 * frac_y);

    let stride = grid_size + 1;
    let v00 = grid[(iy * stride + ix) as usize];
    let v10 = grid[(iy * stride + ix + 1) as usize];
    let v01 = grid[((iy + 1) * stride + ix) as usize];
    let v11 = grid[((iy + 1) * stride + ix + 1) as usize];

    let top = v00 * (1.0 - sx) + v10 * sx;
    let bot = v01 * (1.0 - sx) + v11 * sx;
    top * (1.0 - sy) + bot * sy
}

/// Desaturate an RGBA pixel by blending toward its luminance.
fn desaturate(px: [u8; 4], saturation: f32) -> [u8; 4] {
    let r = px[0] as f32;
    let g = px[1] as f32;
    let b = px[2] as f32;
    // ITU-R BT.601 luminance weights.
    let luma = 0.299 * r + 0.587 * g + 0.114 * b;
    [
        (luma + (r - luma) * saturation) as u8,
        (luma + (g - luma) * saturation) as u8,
        (luma + (b - luma) * saturation) as u8,
        px[3],
    ]
}
