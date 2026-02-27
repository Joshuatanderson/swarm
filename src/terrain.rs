//! Terrain generation: composites desert props onto the base terrain texture.
//!
//! Props (rocks, bushes) are pre-rendered isometric sprites with matching
//! shadow-catcher shadows from the same Blender pipeline as units/buildings.
//! At startup a seeded PRNG scatters them across the terrain, producing a
//! single composited RGBA image for Iced to display.

use image::{imageops, RgbaImage};
use rand::rngs::StdRng;
use rand::{Rng, SeedableRng};

// ── Constants ────────────────────────────────────────────────────────────────

/// Output terrain size in pixels (square).
const TERRAIN_SIZE: u32 = 1024;

/// Deterministic seed for reproducible terrain.
const MAP_SEED: u64 = 42;

/// Radius (px from center) where no props are placed — reserved for the
/// settlement (civic centre + units).
const SETTLEMENT_EXCLUSION_RADIUS: f32 = 120.0;

/// Minimum distance (px) between any two prop centers to avoid overlap.
const MIN_PROP_SPACING: f32 = 25.0;

/// Props aren't placed within this margin of the terrain edge.
const EDGE_MARGIN: u32 = 20;

/// Retry multiplier: max placement attempts = count * RETRY_FACTOR.
const RETRY_FACTOR: u32 = 10;

// ── Prop catalogue ───────────────────────────────────────────────────────────

/// A prop type definition with embedded sprite/shadow bytes and scatter params.
struct PropDef {
    sprite: &'static [u8],
    shadow: &'static [u8],
    min_size: u32,
    max_size: u32,
    count: u32,
}

/// Large granite rock (Sahara texture).
const ROCK_A: PropDef = PropDef {
    sprite: include_bytes!("../assets/prop_rock_a.png"),
    shadow: include_bytes!("../assets/prop_rock_a_shadow.png"),
    min_size: 35,
    max_size: 55,
    count: 12,
};

/// Two-piece world rock.
const ROCK_B: PropDef = PropDef {
    sprite: include_bytes!("../assets/prop_rock_b.png"),
    shadow: include_bytes!("../assets/prop_rock_b_shadow.png"),
    min_size: 30,
    max_size: 50,
    count: 10,
};

/// Angular tall rock — different silhouette.
const ROCK_C: PropDef = PropDef {
    sprite: include_bytes!("../assets/prop_rock_c.png"),
    shadow: include_bytes!("../assets/prop_rock_c_shadow.png"),
    min_size: 25,
    max_size: 40,
    count: 15,
};

/// Dry desert bush (yellowish branches).
const BUSH_DRY: PropDef = PropDef {
    sprite: include_bytes!("../assets/prop_bush_dry.png"),
    shadow: include_bytes!("../assets/prop_bush_dry_shadow.png"),
    min_size: 20,
    max_size: 35,
    count: 18,
};

/// Small green bush — adds color contrast.
const BUSH_SMALL: PropDef = PropDef {
    sprite: include_bytes!("../assets/prop_bush_small.png"),
    shadow: include_bytes!("../assets/prop_bush_small_shadow.png"),
    min_size: 15,
    max_size: 28,
    count: 22,
};

/// All prop types to scatter, ordered back-to-front by typical visual weight
/// (rocks first, then bushes).
const PROP_DEFS: &[&PropDef] = &[&ROCK_A, &ROCK_B, &ROCK_C, &BUSH_DRY, &BUSH_SMALL];

// ── Placement ────────────────────────────────────────────────────────────────

/// A single prop instance to stamp onto the terrain.
struct Placement {
    x: i64,
    y: i64,
    size: u32,
}

/// Generate the composited terrain and return it as an Iced image handle.
///
/// Each prop type's sprite and shadow are decoded once, then stamped at
/// multiple positions and sizes.  Placements are sorted by Y (painter's
/// algorithm) so foreground props correctly overlap background ones.
pub fn generate() -> iced::widget::image::Handle {
    let terrain_bytes: &[u8] = include_bytes!("../assets/terrain_desert.jpg");
    let mut canvas: RgbaImage = image::load_from_memory(terrain_bytes)
        .expect("failed to decode terrain JPEG")
        .to_rgba8();

    // Ensure canvas matches expected size.
    if canvas.width() != TERRAIN_SIZE || canvas.height() != TERRAIN_SIZE {
        canvas = imageops::resize(
            &canvas,
            TERRAIN_SIZE,
            TERRAIN_SIZE,
            imageops::FilterType::Lanczos3,
        );
    }

    let mut rng = StdRng::seed_from_u64(MAP_SEED);
    let center = TERRAIN_SIZE as f32 / 2.0;

    // Collect all placements across prop types, then sort by Y for correct
    // isometric depth ordering (painter's algorithm: back → front).
    let mut all_stamps: Vec<(usize, Placement)> = Vec::new();
    let mut occupied: Vec<(f32, f32)> = Vec::new();

    for (def_idx, def) in PROP_DEFS.iter().enumerate() {
        let placements = scatter(&mut rng, def, center, &occupied);
        for p in &placements {
            occupied.push(prop_center(p));
        }
        for p in placements {
            all_stamps.push((def_idx, p));
        }
    }

    // Sort by Y so lower (further from camera) props render first.
    all_stamps.sort_by(|a, b| a.1.y.cmp(&b.1.y));

    // Decode each prop type's images once.
    let decoded: Vec<(RgbaImage, RgbaImage)> = PROP_DEFS
        .iter()
        .map(|def| {
            let sprite = image::load_from_memory(def.sprite)
                .expect("failed to decode prop sprite")
                .to_rgba8();
            let shadow = image::load_from_memory(def.shadow)
                .expect("failed to decode prop shadow")
                .to_rgba8();
            (sprite, shadow)
        })
        .collect();

    // Stamp each placement: shadow first, then sprite (matches our
    // stack![shadow, sprite] system in the GUI).
    for (def_idx, p) in &all_stamps {
        let (ref sprite, ref shadow) = decoded[*def_idx];

        let shadow_resized =
            imageops::resize(shadow, p.size, p.size, imageops::FilterType::Triangle);
        let sprite_resized =
            imageops::resize(sprite, p.size, p.size, imageops::FilterType::Triangle);

        imageops::overlay(&mut canvas, &shadow_resized, p.x, p.y);
        imageops::overlay(&mut canvas, &sprite_resized, p.x, p.y);
    }

    let pixels = canvas.into_raw();
    iced::widget::image::Handle::from_rgba(TERRAIN_SIZE, TERRAIN_SIZE, pixels)
}

/// Scatter `def.count` instances avoiding the settlement zone and other props.
fn scatter(
    rng: &mut StdRng,
    def: &PropDef,
    center: f32,
    existing: &[(f32, f32)],
) -> Vec<Placement> {
    let mut placements: Vec<Placement> = Vec::new();
    let mut local_centers: Vec<(f32, f32)> = Vec::new();
    let max_attempts = def.count * RETRY_FACTOR;
    let mut attempts: u32 = 0;

    while (placements.len() as u32) < def.count && attempts < max_attempts {
        attempts += 1;

        let size = rng.random_range(def.min_size..=def.max_size);
        let x = rng.random_range(EDGE_MARGIN..(TERRAIN_SIZE - EDGE_MARGIN - size));
        let y = rng.random_range(EDGE_MARGIN..(TERRAIN_SIZE - EDGE_MARGIN - size));

        let cx = x as f32 + size as f32 / 2.0;
        let cy = y as f32 + size as f32 / 2.0;

        // Reject if inside settlement exclusion zone.
        let dx = cx - center;
        let dy = cy - center;
        if (dx * dx + dy * dy).sqrt() < SETTLEMENT_EXCLUSION_RADIUS {
            continue;
        }

        // Reject if too close to any previously placed prop.
        let too_close = existing
            .iter()
            .chain(local_centers.iter())
            .any(|(ex, ey)| {
                let d = ((cx - ex).powi(2) + (cy - ey).powi(2)).sqrt();
                d < MIN_PROP_SPACING
            });
        if too_close {
            continue;
        }

        local_centers.push((cx, cy));
        placements.push(Placement {
            x: x as i64,
            y: y as i64,
            size,
        });
    }

    placements
}

/// Compute the center point of a placement.
fn prop_center(p: &Placement) -> (f32, f32) {
    (
        p.x as f32 + p.size as f32 / 2.0,
        p.y as f32 + p.size as f32 / 2.0,
    )
}
