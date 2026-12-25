//! How much memory the conversion of a mod's models and pictures takes
//! (mod manager M5). Each conversion says how much it needs before it takes
//! it, so that several of them together stay within a limit. This program
//! counts every byte that is reserved, so its tests run one after the other.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

use fmt_odyssey::mdl_write::GameTarget;
use odyssey_mdl::glb::{GlbBuilder, GltfAnimChannel, GltfAnimSampler, GltfAnimTarget};
use odyssey_mdl::glb::{GltfAnimation, GltfMesh, GltfNode, GltfPrimitive, GltfSkin};
use odyssey_mdl::mod_source::{self, Made, ModelFiles, Refusal};

struct Counting;

static NOW: AtomicUsize = AtomicUsize::new(0);
static MOST: AtomicUsize = AtomicUsize::new(0);
static ALONE: Mutex<()> = Mutex::new(());

fn add(bytes: usize) {
    MOST.fetch_max(NOW.fetch_add(bytes, Relaxed) + bytes, Relaxed);
}

// SAFETY: every call goes to `System` with the values it came with.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        add(layout.size());
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        add(layout.size());
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        NOW.fetch_sub(layout.size(), Relaxed);
        unsafe { System.dealloc(at, layout) }
    }

    unsafe fn realloc(&self, at: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        // Both can be there while the bytes move.
        add(size);
        NOW.fetch_sub(layout.size(), Relaxed);
        unsafe { System.realloc(at, layout, size) }
    }
}

#[global_allocator]
static COUNTING: Counting = Counting;

const MB: usize = 1 << 20;

/// What `work` returns, and the most bytes that it had at any moment on top
/// of what was there before.
fn measured<T>(work: impl FnOnce() -> T) -> (T, usize) {
    let before = NOW.load(Relaxed);
    MOST.store(before, Relaxed);
    let result = work();
    (result, MOST.load(Relaxed) - before)
}

/// Runs `convert` with no memory, then with what it asks for, and so on. Each
/// step must stay within what it was allowed. `file` is the size of the
/// source, which was read before.
fn stays_within<T>(
    what: &str,
    file: usize,
    convert: impl Fn(u64) -> Result<Made<T>, Refusal>,
) -> usize {
    let mut allowed = file;
    loop {
        let (made, used) = measured(|| convert(allowed as u64));
        let used = used + file;
        eprintln!("{what}: {} of {} MB", used / MB, allowed / MB);
        assert!(
            used <= allowed.max(file + MB),
            "{what} used {used} of {allowed} bytes"
        );
        match made.expect(what) {
            Made::Done(_) => return allowed,
            Made::Needs(more) => {
                assert!(more as usize > allowed, "{what} asks for more each time");
                allowed = more as usize;
            }
        }
    }
}

/// A `.png` with `wide` by `high` pixels of the kind `P`, all black. It is a
/// small file.
fn png<P>(wide: u32, high: u32) -> Vec<u8>
where
    P: image::Pixel + image::PixelWithColorType,
    [P::Subpixel]: image::EncodableLayout,
{
    let mut out = std::io::Cursor::new(Vec::new());
    (image::ImageBuffer::<P, Vec<P::Subpixel>>::new(wide, high))
        .write_to(&mut out, image::ImageFormat::Png)
        .expect("writes the picture");
    out.into_inner()
}

#[test]
fn a_picture_stays_within_its_memory() {
    let _alone = ALONE.lock();
    for (what, png) in [
        ("16-bit colours", png::<image::Rgba<u16>>(4096, 4096)),
        ("8-bit colours", png::<image::Rgba<u8>>(4096, 4096)),
        ("no see-through parts", png::<image::Rgb<u8>>(4096, 2048)),
        ("grey", png::<image::Luma<u8>>(4096, 4096)),
        ("not in blocks", png::<image::Rgba<u8>>(2046, 2046)),
        ("small", png::<image::Rgba<u8>>(64, 64)),
    ] {
        stays_within(what, png.len(), |memory| {
            mod_source::picture("picture", &png, None, memory)
        });
    }
}

/// A model with `meshes` meshes of `vertices` vertices, one on each node.
fn model(meshes: usize, vertices: usize, skin: bool) -> GlbBuilder {
    let mut out = GlbBuilder::new("test");
    let places: Vec<[f32; 3]> = (0..vertices)
        .map(|at| [at as f32 * 1e-3, (at % 7) as f32, (at % 11) as f32])
        .collect();
    let triangles: Vec<u16> = (0..vertices as u16)
        .flat_map(|at| [at, (at + 1) % vertices as u16, (at + 2) % vertices as u16])
        .collect();
    let mut attributes = vec![
        ("POSITION", out.push_vec3(&places, None, true)),
        ("NORMAL", out.push_vec3(&places, None, false)),
        ("TEXCOORD_0", out.push_vec2(&vec![[0.5; 2]; vertices], None)),
    ];
    if skin {
        let joints: Vec<[u16; 4]> = (0..vertices as u16).map(|at| [at % 300; 4]).collect();
        attributes.push(("JOINTS_0", out.push_joints_u16(&joints)));
        let weights = vec![[1.0, 0.0, 0.0, 0.0]; vertices];
        attributes.push(("WEIGHTS_0", out.push_vec4(&weights, None)));
    }
    let indices = Some(out.push_indices_u16(&triangles));
    out.root.meshes.push(GltfMesh {
        name: None,
        primitives: vec![GltfPrimitive {
            attributes: (attributes.into_iter())
                .map(|(name, at)| (name.to_string(), at))
                .collect(),
            indices,
            material: None,
            mode: None,
        }],
        replaces: false,
    });
    for at in 0..meshes {
        out.root.scenes[0].nodes.push(at);
        out.root.nodes.push(GltfNode {
            name: Some(format!("mesh_{at}")),
            mesh: Some(0),
            skin: skin.then_some(0),
            ..GltfNode::default()
        });
    }
    out
}

/// The bytes of the `.glb` of `model`.
fn bytes(model: GlbBuilder) -> Vec<u8> {
    model.finish().to_bytes().expect("writes the .glb")
}

#[test]
fn a_model_stays_within_its_memory() {
    let _alone = ALONE.lock();
    let plain = "[model]\nclassification = \"placeable\"\n";
    let mut cases = vec![
        (
            "many vertices",
            bytes(model(15, 60_000, false)),
            plain.to_string(),
        ),
        (
            "one small mesh",
            bytes(model(1, 60, false)),
            plain.to_string(),
        ),
    ];

    let mut skinned = model(49, 3_000, true);
    for at in 0..600 {
        skinned.root.scenes[0].nodes.push(skinned.root.nodes.len());
        skinned.root.nodes.push(GltfNode {
            name: Some(format!("bone_{at}")),
            ..GltfNode::default()
        });
    }
    let matrices = skinned.push_mat4(&vec![glam::DMat4::IDENTITY; 600]);
    skinned.root.skins.push(GltfSkin {
        name: None,
        joints: (49..649).collect(),
        inverse_bind_matrices: Some(matrices),
        skeleton: None,
    });
    cases.push(("skins", bytes(skinned), plain.to_string()));

    let mut moving = model(1, 60, false);
    let times: Vec<f32> = (0..12_000).map(|at| at as f32 * 0.01).collect();
    let input = moving.push_f32_scalar(&times, None);
    let output = moving.push_vec4(&vec![[0.0, 0.0, 0.0, 1.0]; times.len()], None);
    let samplers = vec![GltfAnimSampler {
        input,
        interpolation: None,
        output,
    }];
    let channel = GltfAnimChannel {
        sampler: 0,
        target: GltfAnimTarget {
            node: Some(0),
            path: "rotation".into(),
        },
    };
    for at in 0..60 {
        moving.root.animations.push(GltfAnimation {
            name: Some(format!("turn_{at}")),
            channels: vec![channel.clone()],
            samplers: samplers.clone(),
        });
    }
    cases.push(("animations", bytes(moving), plain.to_string()));

    // The JSON part of this file is much larger in memory than on the disk.
    let mut names = model(1, 60, false);
    let part = &mut names.root.meshes[0].primitives[0];
    let places = part.attributes["POSITION"];
    for at in 0..400_000 {
        part.attributes.insert(format!("{at:x}"), places);
    }
    cases.push(("attributes", bytes(names), plain.to_string()));

    // So is this sidecar.
    let numbers = "0,".repeat(400_000);
    let long = format!("{plain}[[animations]]\nname = \"a\"\nevents = [{numbers}]\n");
    cases.push(("sidecar", bytes(model(1, 60, false)), long));

    for (what, glb, sidecar) in cases {
        let file = glb.len() + sidecar.len();
        let files = ModelFiles::Glb(&glb, Some(&sidecar));
        // The last file ends in a refusal, after kjk read all of it.
        stays_within(what, file, |memory| {
            match mod_source::model("model", files, GameTarget::Kotor2, memory) {
                Ok(Made::Needs(more)) => Ok(Made::Needs(more)),
                Ok(Made::Done(_)) => Ok(Made::Done(())),
                Err(why) => {
                    eprintln!("{what}: {}", why.why);
                    Ok(Made::Done(()))
                }
            }
        });
    }
}
