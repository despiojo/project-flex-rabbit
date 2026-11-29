import bpy, bmesh, os, sys
# Regenerates blender-demo.glb (Blender 5.3):
#   blender --background --factory-startup --python blender-demo.py -- <output dir>
out = sys.argv[sys.argv.index("--") + 1]
bpy.ops.wm.read_factory_settings(use_empty=True)
os.makedirs(out, exist_ok=True)
# Rock: dynamic body centred at the origin.
bpy.ops.mesh.primitive_ico_sphere_add(subdivisions=1, radius=0.4, location=(0, 0, 0))
rock = bpy.context.active_object
rock.name = "Rock"
# Valley: closed static solid, a trench profile in Blender XZ extruded along Y.
# Blender Z-up becomes glTF Y-up; the end caps keep it visible from the side camera.
profile = [(-4, 0.0), (4, 0.0), (4, 1.45), (1.2, 0.25), (-1.2, 0.25), (-4, 1.45)]
n = len(profile)
verts = [(x, -1, z) for x, z in profile] + [(x, 1, z) for x, z in profile]
faces = [tuple(range(n)), tuple(range(2 * n - 1, n - 1, -1))]
faces += [(i, (i + 1) % n, n + (i + 1) % n, n + i) for i in range(n)]
mesh = bpy.data.meshes.new("Valley")
mesh.from_pydata(verts, [], faces)
bm = bmesh.new(); bm.from_mesh(mesh)
bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
bm.to_mesh(mesh); bm.free()
valley = bpy.data.objects.new("Valley", mesh)
bpy.context.scene.collection.objects.link(valley)
path = os.path.join(out, "blender-demo.glb")
bpy.ops.export_scene.gltf(filepath=path, export_format="GLB", export_yup=True,
                          export_apply=True, export_materials="NONE")
print("EXPORTED", path, os.path.getsize(path), bpy.app.version_string)