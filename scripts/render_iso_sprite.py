"""Render a COLLADA mesh + texture as an isometric transparent PNG sprite.

Usage (body only):
    blender --background --python render_iso_sprite.py -- \
        --mesh models/f_dress.dae \
        --texture models/dress_female_01.png \
        --output assets/unit_villager_iso.png

Usage (body + head prop):
    blender --background --python render_iso_sprite.py -- \
        --mesh models/f_dress.dae \
        --texture models/dress_female_01.png \
        --prop prop-head:models/head_ptol_female.dae:models/maur_fem_a.dds \
        --output assets/unit_villager_iso.png

Usage (body + head prop + directional shadow):
    blender --background --python render_iso_sprite.py -- \
        --mesh models/f_dress.dae \
        --texture models/dress_female_01.png \
        --prop prop-head:models/head_ptol_female.dae:models/maur_fem_a.dds \
        --output assets/unit_villager_iso.png \
        --shadow-output assets/unit_villager_shadow.png

The --prop flag takes BONE:MESH:TEXTURE and snaps the prop mesh to the
named bone's position in the body armature.  Multiple --prop flags are
allowed.

The --shadow-output flag renders a second pass using Cycles shadow catcher:
a ground plane catches the directional shadow from the mesh, producing
a shadow-on-transparent PNG pixel-aligned with the sprite.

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

# Light: RTS genre standard — upper-left light, shadows to lower-right.
# 45° elevation (X=45°) gives shadow length ≈ unit height (the genre convention).
# Z=0° empirically casts shadows to the lower-right in our isometric camera setup.
LIGHT_ENERGY = 3.0
LIGHT_ROT_X_DEG = 45.0
LIGHT_ROT_Z_DEG = 0.0

# Ambient light (matches 0 A.D. ambient color ~(0.31, 0.37, 0.52) from LightEnv.cpp).
# This fills shadow-facing sides so the figure is visible from the camera.
AMBIENT_COLOR = (0.31, 0.37, 0.52, 1.0)
AMBIENT_STRENGTH = 1.0

# Default render size.
DEFAULT_SIZE = 256

# Render samples (Eevee — fast, good enough for sprites).
RENDER_SAMPLES = 64

# Shadow pass (Cycles shadow catcher).
SHADOW_RENDER_SAMPLES = 32
SHADOW_PLANE_SIZE = 20


def parse_args():
    """Parse CLI args after the Blender `--` separator."""
    # Everything after "--" in the blender command line.
    argv = sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else []
    parser = argparse.ArgumentParser(description="Render isometric sprite from COLLADA mesh")
    parser.add_argument("--mesh", help="Path to .dae mesh file (fallback mode)")
    parser.add_argument("--texture", help="Path to base texture PNG/DDS (fallback mode)")
    parser.add_argument("--prop", action="append", default=[],
                        help="BONE:MESH:TEXTURE — attach prop mesh at armature bone")
    parser.add_argument("--actor", help="Path to 0 A.D. actor XML (actor mode, needs addon)")
    parser.add_argument("--output", required=True, help="Output PNG path")
    parser.add_argument("--shadow-output", help="Shadow PNG path (Cycles shadow catcher)")
    parser.add_argument("--size", type=int, default=DEFAULT_SIZE, help="Render size in pixels (square)")
    parser.add_argument("--alpha-clip", action="store_true",
                        help="Enable alpha clipping (for billboard/vegetation meshes)")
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


def apply_texture(objects, texture_path, alpha_clip=False):
    """Connect a texture image to the existing material's Principled BSDF.

    The COLLADA importer already creates a material with a Principled BSDF
    and preserves the mesh's UV layer.  We just need to add an Image Texture
    node, point it at our file, and wire it into Base Color.  If no existing
    material is found, we create one from scratch as a fallback.

    When alpha_clip is True, the texture's alpha channel is wired to the
    material's Alpha input and alpha clipping is enabled.  This is needed
    for billboard/cross-plane vegetation meshes but must NOT be used for
    UV-mapped character meshes (whose textures have large transparent
    regions in the UV padding that would incorrectly clip the mesh).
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

        if alpha_clip:
            # Wire alpha and enable clipping for vegetation/billboard meshes.
            links.new(tex_node.outputs["Alpha"], bsdf.inputs["Alpha"])
            try:
                mat.surface_render_method = "DITHERED"
            except AttributeError:
                mat.blend_method = "CLIP"
                mat.alpha_threshold = 0.5


def attach_prop(armature_objects, bone_name, mesh_path, texture_path):
    """Import a prop mesh and position it at the named bone in the armature.

    Returns the list of newly imported objects so they can be included in
    bounding-box calculations.
    """
    import bpy
    import mathutils

    # Find the armature from the body import.
    arm_obj = None
    for obj in armature_objects:
        if obj.type == "ARMATURE":
            arm_obj = obj
            break
    if arm_obj is None:
        print(f"WARNING: No armature found, cannot attach prop to bone '{bone_name}'")
        return []

    # Get bone world-space position.
    bone = arm_obj.data.bones.get(bone_name)
    if bone is None:
        print(f"WARNING: Bone '{bone_name}' not found in armature")
        print(f"  Available bones: {[b.name for b in arm_obj.data.bones]}")
        return []

    bone_world_pos = arm_obj.matrix_world @ bone.head_local

    # Import the prop mesh.
    prop_objects = import_collada(mesh_path)
    if not prop_objects:
        print(f"WARNING: No objects imported from {mesh_path}")
        return []

    # Apply texture to prop meshes.
    if texture_path:
        apply_texture(prop_objects, texture_path)

    # Position prop at the bone and fix scale.
    # 0 A.D. prop meshes are often exported with a 0.01 scale factor baked
    # into the object transform.  We reset scale to 1.0 so the raw vertex
    # coordinates (which are in the same unit system as the body) are used
    # directly.
    for obj in prop_objects:
        if obj.type in ("MESH", "ARMATURE"):
            obj.scale = (1.0, 1.0, 1.0)
            obj.location = bone_world_pos

    return prop_objects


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

    # Ambient light via world background (fills shadow-facing sides).
    # film_transparent keeps the background alpha=0 while the world shader
    # still contributes illumination to the scene.
    world = bpy.data.worlds.get("World") or bpy.data.worlds.new("World")
    scene.world = world
    world.use_nodes = True
    bg = world.node_tree.nodes.get("Background")
    if bg is None:
        bg = world.node_tree.nodes.new("ShaderNodeBackground")
    bg.inputs["Color"].default_value = AMBIENT_COLOR
    bg.inputs["Strength"].default_value = AMBIENT_STRENGTH


def render(output_path):
    """Render the scene to the given path."""
    import bpy

    out = os.path.abspath(output_path)
    os.makedirs(os.path.dirname(out), exist_ok=True)
    bpy.context.scene.render.filepath = out
    bpy.ops.render.render(write_still=True)
    print(f"Rendered: {out}")


def render_shadow(all_objects, cam_obj, output_path, size):
    """Render a directional shadow using Cycles shadow catcher.

    A ground plane is placed at the mesh's lowest point and set as a shadow
    catcher.  The mesh objects are hidden from the camera (so only the shadow
    is visible) but still cast shadows.  Cycles renders the shadow onto a
    transparent background, pixel-aligned with the sprite pass.
    """
    import bpy
    import mathutils

    scene = bpy.context.scene

    # Find ground level (min Z across all mesh bounding boxes).
    min_z = float("inf")
    mesh_objects = [o for o in all_objects if o.type == "MESH"]
    for obj in mesh_objects:
        for corner in obj.bound_box:
            world_co = obj.matrix_world @ mathutils.Vector(corner)
            min_z = min(min_z, world_co.z)

    # Add shadow catcher plane at ground level.
    bpy.ops.mesh.primitive_plane_add(size=SHADOW_PLANE_SIZE, location=(0, 0, min_z))
    plane = bpy.context.object
    plane.name = "ShadowCatcher"
    plane.is_shadow_catcher = True

    # Hide ALL mesh objects from camera (not just the originals — animation
    # imports may have created additional objects in the scene).  The shadow
    # catcher plane is excluded since it was just added above.
    scene_meshes = [o for o in bpy.data.objects if o.type == "MESH" and o != plane]
    for obj in scene_meshes:
        obj.visible_camera = False

    # Switch to Cycles for proper shadow catcher support.
    scene.render.engine = "CYCLES"
    scene.cycles.samples = SHADOW_RENDER_SAMPLES
    scene.cycles.device = "CPU"

    # Render shadow pass.
    out = os.path.abspath(output_path)
    os.makedirs(os.path.dirname(out), exist_ok=True)
    scene.render.filepath = out
    bpy.ops.render.render(write_still=True)
    print(f"Shadow rendered: {out}")

    # Cleanup: restore mesh visibility, remove plane, restore EEVEE.
    for obj in scene_meshes:
        obj.visible_camera = True
    bpy.data.objects.remove(plane, do_unlink=True)
    scene.render.engine = "BLENDER_EEVEE_NEXT"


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
        apply_texture(objects, args.texture, alpha_clip=args.alpha_clip)

    # Attach prop meshes to armature bones.
    all_objects = list(objects)
    for prop_spec in args.prop:
        parts = prop_spec.split(":")
        if len(parts) != 3:
            print(f"ERROR: --prop requires BONE:MESH:TEXTURE, got: {prop_spec}")
            sys.exit(1)
        bone_name, prop_mesh, prop_tex = parts
        prop_objs = attach_prop(objects, bone_name, prop_mesh, prop_tex)
        all_objects.extend(prop_objs)

    center_and_fit(all_objects, cam)
    render(args.output)
    if args.shadow_output:
        render_shadow(all_objects, cam, args.shadow_output, args.size)


if __name__ == "__main__":
    main()
