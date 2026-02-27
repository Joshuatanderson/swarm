"""Render a COLLADA mesh + texture as an isometric transparent PNG sprite.

Usage (fallback mode — raw .dae + texture):
    blender --background --python render_iso_sprite.py -- \
        --mesh ../models/f_dress.dae \
        --texture ../models/dress_female_01.png \
        --output ../assets/unit_villager_iso.png \
        --size 256

Usage (actor mode — 0 A.D. actor XML, requires Pyrogenesis addon):
    blender --background --python render_iso_sprite.py -- \
        --actor ../models/ptol_female_citizen.xml \
        --output ../assets/unit_villager_iso.png \
        --size 256

The script sets up an orthographic camera at a classic isometric angle
(RotX ≈ 60°, RotZ = 45°) and renders to a transparent PNG.
"""

import argparse
import math
import os
import sys

# ── Constants ────────────────────────────────────────────────────────────────

# Isometric camera angles (degrees).
CAMERA_ROT_X_DEG = 60.0
CAMERA_ROT_Z_DEG = 45.0

# Camera distance from origin (ortho — distance only affects clipping, not size).
CAMERA_DISTANCE = 5.0

# Ortho scale controls how much of the scene is visible.
CAMERA_ORTHO_SCALE = 2.0

# Light energy (sun lamp).
LIGHT_ENERGY = 3.0
LIGHT_ROT_X_DEG = 50.0
LIGHT_ROT_Z_DEG = 30.0

# Default render size.
DEFAULT_SIZE = 256

# Render samples (Eevee — fast, good enough for sprites).
RENDER_SAMPLES = 64


def parse_args():
    """Parse CLI args after the Blender `--` separator."""
    # Everything after "--" in the blender command line.
    argv = sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else []
    parser = argparse.ArgumentParser(description="Render isometric sprite from COLLADA mesh")
    parser.add_argument("--mesh", help="Path to .dae mesh file (fallback mode)")
    parser.add_argument("--texture", help="Path to base texture PNG (fallback mode)")
    parser.add_argument("--actor", help="Path to 0 A.D. actor XML (actor mode, needs addon)")
    parser.add_argument("--output", required=True, help="Output PNG path")
    parser.add_argument("--size", type=int, default=DEFAULT_SIZE, help="Render size in pixels (square)")
    return parser.parse_args(argv)


def clear_scene():
    """Remove all default objects from the scene."""
    import bpy

    bpy.ops.object.select_all(action="SELECT")
    bpy.ops.object.delete()


def setup_camera():
    """Create an orthographic camera at the isometric angle."""
    import bpy

    bpy.ops.object.camera_add()
    cam_obj = bpy.context.object
    cam_obj.name = "IsoCam"
    cam = cam_obj.data
    cam.type = "ORTHO"
    cam.ortho_scale = CAMERA_ORTHO_SCALE

    rot_x = math.radians(CAMERA_ROT_X_DEG)
    rot_z = math.radians(CAMERA_ROT_Z_DEG)
    cam_obj.rotation_euler = (rot_x, 0.0, rot_z)

    # Position: offset along the camera's look direction.
    cam_obj.location = (
        CAMERA_DISTANCE * math.sin(rot_z) * math.cos(rot_x),
        -CAMERA_DISTANCE * math.cos(rot_z) * math.cos(rot_x),
        CAMERA_DISTANCE * math.sin(rot_x),
    )

    bpy.context.scene.camera = cam_obj
    return cam_obj


def setup_light():
    """Add a sun lamp for even lighting."""
    import bpy

    bpy.ops.object.light_add(type="SUN")
    light = bpy.context.object
    light.name = "IsoSun"
    light.data.energy = LIGHT_ENERGY
    light.rotation_euler = (
        math.radians(LIGHT_ROT_X_DEG),
        0.0,
        math.radians(LIGHT_ROT_Z_DEG),
    )
    return light


def import_collada(mesh_path):
    """Import a COLLADA .dae file and return the imported objects."""
    import bpy

    before = set(bpy.data.objects)
    bpy.ops.wm.collada_import(filepath=os.path.abspath(mesh_path))
    after = set(bpy.data.objects)
    return list(after - before)


def apply_texture(objects, texture_path):
    """Connect a texture image to the existing material's Principled BSDF.

    The COLLADA importer already creates a material with a Principled BSDF
    and preserves the mesh's UV layer.  We just need to add an Image Texture
    node, point it at our file, and wire it into Base Color.  If no existing
    material is found, we create one from scratch as a fallback.
    """
    import bpy

    tex_path = os.path.abspath(texture_path)
    img = bpy.data.images.load(tex_path)

    for obj in objects:
        if obj.type != "MESH":
            continue

        # Use the first existing material, or create one.
        if obj.data.materials:
            mat = obj.data.materials[0]
        else:
            mat = bpy.data.materials.new(name="SpriteMat")
            mat.use_nodes = True
            obj.data.materials.append(mat)

        if not mat.use_nodes:
            mat.use_nodes = True

        nodes = mat.node_tree.nodes
        links = mat.node_tree.links

        # Find or create the Principled BSDF.
        bsdf = None
        for node in nodes:
            if node.type == "BSDF_PRINCIPLED":
                bsdf = node
                break
        if bsdf is None:
            bsdf = nodes.new("ShaderNodeBsdfPrincipled")

        # Add Image Texture node and wire to Base Color.
        tex_node = nodes.new("ShaderNodeTexImage")
        tex_node.image = img
        tex_node.location = (bsdf.location.x - 300, bsdf.location.y)
        links.new(tex_node.outputs["Color"], bsdf.inputs["Base Color"])


def center_and_fit(objects, cam_obj):
    """Point the camera at the mesh center and adjust ortho scale to fit.

    Instead of moving the mesh (which breaks armature parenting), we
    reposition the camera so its aim point is the mesh's bounding-box center.
    """
    import mathutils

    # Compute world-space bounding box across all mesh objects.
    min_co = mathutils.Vector((float("inf"),) * 3)
    max_co = mathutils.Vector((float("-inf"),) * 3)
    for obj in objects:
        if obj.type == "MESH":
            for corner in obj.bound_box:
                world_co = obj.matrix_world @ mathutils.Vector(corner)
                min_co.x = min(min_co.x, world_co.x)
                min_co.y = min(min_co.y, world_co.y)
                min_co.z = min(min_co.z, world_co.z)
                max_co.x = max(max_co.x, world_co.x)
                max_co.y = max(max_co.y, world_co.y)
                max_co.z = max(max_co.z, world_co.z)

    center = (min_co + max_co) / 2.0
    extent = max_co - min_co

    # Point camera at the mesh center by offsetting along the camera's
    # forward direction (negative local Z).
    forward = cam_obj.matrix_world.to_quaternion() @ mathutils.Vector((0, 0, -1))
    cam_obj.location = center - forward * CAMERA_DISTANCE

    # Set ortho scale to fit the max extent with padding.
    padding_factor = 1.3
    cam_obj.data.ortho_scale = max(extent.x, extent.y, extent.z) * padding_factor


def setup_render(size):
    """Configure render settings for transparent PNG output."""
    import bpy

    scene = bpy.context.scene
    scene.render.engine = "BLENDER_EEVEE_NEXT"
    scene.render.resolution_x = size
    scene.render.resolution_y = size
    scene.render.film_transparent = True
    scene.render.image_settings.file_format = "PNG"
    scene.render.image_settings.color_mode = "RGBA"
    scene.eevee.taa_render_samples = RENDER_SAMPLES


def render(output_path):
    """Render the scene to the given path."""
    import bpy

    out = os.path.abspath(output_path)
    os.makedirs(os.path.dirname(out), exist_ok=True)
    bpy.context.scene.render.filepath = out
    bpy.ops.render.render(write_still=True)
    print(f"Rendered: {out}")


def main():
    args = parse_args()

    if not args.mesh and not args.actor:
        print("ERROR: Provide either --mesh (fallback) or --actor (addon mode)")
        sys.exit(1)

    clear_scene()
    cam = setup_camera()
    setup_light()
    setup_render(args.size)

    if args.actor:
        # Actor mode: would require the Pyrogenesis Blender addon.
        print("Actor mode not yet implemented — use --mesh + --texture fallback.")
        sys.exit(1)

    objects = import_collada(args.mesh)
    if not objects:
        print(f"ERROR: No objects imported from {args.mesh}")
        sys.exit(1)

    if args.texture:
        apply_texture(objects, args.texture)

    center_and_fit(objects, cam)
    render(args.output)


if __name__ == "__main__":
    main()
