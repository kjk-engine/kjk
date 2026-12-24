//! The probe of a room that moves while its area's merged structure is being
//! built (`settle_rooms`). It runs on wgpu's empty backend, which makes every
//! resource and draws nothing, so it needs no graphics card. It therefore
//! checks which rows and places are handed to the graphics card, and not what
//! a ray hits.

use std::sync::Mutex;
use std::sync::PoisonError;
use std::time::Duration;

use bevy::ecs::system::RunSystemOnce;
use bevy::mesh::{Indices, MeshVertexBufferLayouts, PrimitiveTopology};
use bevy::render::mesh::allocator::allocate_and_free_meshes;
use bevy::render::render_asset::ExtractedAssets;
use bevy::render::renderer::RenderAdapter;

use super::*;

const SLOT: StreamSlot = StreamSlot(1);

/// The triangles of each of the two rooms. Both together are more than the
/// triangle table holds at first, and take four frames to write.
const TRIANGLES: u32 = 100_000;

/// How long the thread that packs the rows may take.
const PATIENCE: Duration = Duration::from_secs(60);

/// The probes of the ray tracing structures (`kjk sim probes --only "ray
/// tracing rooms"`).
pub fn room_probes() -> sim::probe::Checks {
    vec![(
        "a room that moves while its structure is built ends up where it moved to",
        moved_while_built(),
    )]
}

/// The two rooms of an area, and what `build` keeps to call `settle_rooms`.
struct Area {
    world: World,
    device: RenderDevice,
    queue: RenderQueue,
    /// The errors that no call caught.
    errors: Arc<Mutex<Vec<String>>>,
    structures: RayStructures,
    rooms: BTreeMap<StreamSlot, SlotRoomList>,
}

impl Area {
    fn new() -> Result<Area, String> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::NOOP,
            backend_options: wgpu::BackendOptions {
                noop: wgpu::NoopBackendOptions {
                    enable: true,
                    ..default()
                },
                ..default()
            },
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let adapter = bevy::tasks::block_on(
            instance.request_adapter(&wgpu::RequestAdapterOptions::default()),
        )
        .map_err(|error| format!("no empty backend: {error}"))?;
        let (device, queue) =
            bevy::tasks::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
                label: Some("ray_structures probe"),
                required_features: wgpu::Features::EXPERIMENTAL_RAY_QUERY,
                required_limits: adapter.limits(),
                // SAFETY: the empty backend runs nothing on a graphics card.
                experimental_features: unsafe { wgpu::ExperimentalFeatures::enabled() },
                ..default()
            }))
            .map_err(|error| format!("no device on the empty backend: {error}"))?;
        let errors: Arc<Mutex<Vec<String>>> = Arc::default();
        let kept = errors.clone();
        device.on_uncaptured_error(Arc::new(move |error: wgpu::Error| {
            kept.lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(error.to_string());
        }));
        let (device, queue) = (RenderDevice::new(device), RenderQueue::new(queue));

        // One triangle is mesh enough, as the rows come from `RoomDraw::tris`.
        let mesh = Mesh::new(PrimitiveTopology::TriangleList, default())
            .with_inserted_attribute(
                Mesh::ATTRIBUTE_POSITION,
                vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            )
            .with_inserted_indices(Indices::U32(vec![0, 1, 2]));
        let ids = [1_u128, 2].map(|n| AssetId::<Mesh>::Uuid {
            uuid: bevy::asset::uuid::Uuid::from_u128(n),
        });
        let mut layouts = MeshVertexBufferLayouts::default();
        let mut meshes = RenderAssets::<RenderMesh>::default();
        for id in ids {
            meshes.insert(
                id,
                RenderMesh {
                    vertex_count: 3,
                    aabb_center: Vec3::ZERO,
                    buffer_info: RenderMeshBufferInfo::Indexed {
                        count: 3,
                        index_format: bevy::render::render_resource::IndexFormat::Uint32,
                    },
                    key_bits: bevy::mesh::BaseMeshPipelineKey::empty(),
                    layout: mesh.get_mesh_vertex_buffer_layout(&mut layouts),
                },
            );
        }
        let mut world = World::new();
        world.insert_resource(MeshAllocatorSettings {
            extra_buffer_usages: BufferUsages::BLAS_INPUT,
            ..default()
        });
        world.insert_resource(RenderAdapter::new(adapter));
        world.insert_resource(device.clone());
        world.insert_resource(queue.clone());
        world.insert_resource(layouts);
        world.insert_resource(meshes);
        world.insert_resource(ExtractedAssets::<RenderMesh> {
            extracted: ids.map(|id| (id, mesh.clone())).into(),
            ..default()
        });
        world.init_resource::<MeshAllocator>();
        world
            .run_system_once(allocate_and_free_meshes)
            .map_err(|error| error.to_string())?;

        let tris = Arc::new(vec![
            RayTriLocal {
                albedo_flags: 7,
                emissive_rgb9e5: 0,
                local_normal: [1.0, 0.0, 0.0],
            };
            TRIANGLES as usize
        ]);
        let list = ids
            .iter()
            .zip(0..)
            .map(|(&mesh, room)| RoomDraw {
                mesh,
                placed: Mat4::IDENTITY,
                room,
                tris: Some(tris.clone()),
            })
            .collect();
        let structures =
            make_structures(&device, &queue).ok_or("the empty backend made no structures")?;
        Ok(Area {
            world,
            device,
            queue,
            errors,
            structures,
            rooms: BTreeMap::from([(
                SLOT,
                SlotRoomList {
                    generation: 1,
                    list,
                },
            )]),
        })
    }

    /// Turns the second room by `degrees` about the upright axis and moves
    /// it as many units, as `gather_rooms` lists a room that moved. The turn
    /// changes the normals in the room's rows.
    fn turn(&mut self, degrees: f32) {
        if let Some(rooms) = self.rooms.get_mut(&SLOT) {
            rooms.generation += 1;
            rooms.list[1].placed = Mat4::from_rotation_translation(
                Quat::from_rotation_y(degrees.to_radians()),
                Vec3::X * degrees,
            );
        }
    }

    /// One frame of `settle_rooms`. Returns the places of the geometries of
    /// each structure that the frame builds.
    fn frame(&mut self) -> Vec<Vec<[f32; 12]>> {
        self.structures.frame += 1;
        let frame = self.structures.frame;
        let RayStructures {
            merged_rooms,
            room_geoms,
            room_tris,
            rooms_since,
            ..
        } = &mut self.structures;
        for (&slot, list) in &self.rooms {
            let since = rooms_since.entry(slot).or_insert((list.generation, frame));
            if since.0 != list.generation {
                *since = (list.generation, frame);
            }
        }
        settle_rooms(
            merged_rooms,
            &self.rooms,
            rooms_since,
            SLOT,
            1,
            (frame, geometries_per(&self.device), false),
            (
                self.world.resource::<RenderAssets<RenderMesh>>(),
                self.world.resource::<MeshAllocator>(),
            ),
            (&self.device, &self.queue),
            (room_geoms, room_tris),
        )
        .into_iter()
        .map(|(_, _, inputs)| inputs.iter().map(|input| input.placed).collect())
        .collect()
    }

    fn slot(&self) -> Result<&SlotMergedRooms, String> {
        self.structures
            .merged_rooms
            .slots
            .get(&SLOT)
            .ok_or_else(|| "the area has no entry".into())
    }

    /// The rows of the traced structures, one after another.
    fn traced(&self) -> Result<Vec<u8>, String> {
        Ok(self
            .slot()?
            .parts
            .iter()
            .flat_map(|part| part.rows.bytes.iter().copied())
            .collect())
    }

    /// The rows for the rooms as they are listed now.
    fn wanted(&self) -> Vec<u8> {
        pack_rooms(&self.rooms[&SLOT].list).bytes
    }

    /// Runs frames until some rows of a new structure are written and some
    /// are not. `traced` must be traced in each of them.
    fn half_written(&mut self, traced: &[u8]) -> Result<(), String> {
        let begun = Instant::now();
        loop {
            let built = self.frame();
            if !built.is_empty() || self.traced()? != traced {
                return Err("the structure was finished before the room could move".into());
            }
            let next = self.slot()?.next.as_ref();
            if let Some(writing) = next.and_then(|next| next.writing.as_ref())
                && writing.written > 0
            {
                return Ok(());
            }
            if begun.elapsed() > PATIENCE {
                return Err("no rows were written".into());
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Checks that the build under way is given up in the frame after a room
    /// moved, and that no other one begins until the rooms have stood still
    /// for `STABLE_FRAMES` frames. `traced` must be traced meanwhile, and it
    /// alone may keep a place in the triangle table.
    fn given_up(&mut self, traced: &[u8]) -> Result<(), String> {
        for still in 0..STABLE_FRAMES {
            let built = self.frame();
            if self.slot()?.next.is_some() || !built.is_empty() {
                return Err(format!(
                    "a structure is being built {still} frames after the room moved"
                ));
            }
            if self.traced()? != traced {
                return Err(format!(
                    "other rows are traced {still} frames after the room moved"
                ));
            }
            self.table_holds(traced)?;
        }
        Ok(())
    }

    /// Runs frames until a structure is built, and checks that it holds the
    /// rooms where they are listed now. `traced` must be traced until then.
    fn built(&mut self, traced: &[u8]) -> Result<(), String> {
        let begun = Instant::now();
        let places = loop {
            let mut built = self.frame();
            if let Some(places) = built.pop() {
                break places;
            }
            if self.traced()? != traced {
                return Err("other rows are traced before the structure is built".into());
            }
            if begun.elapsed() > PATIENCE {
                return Err("the structure was not built again".into());
            }
            std::thread::sleep(Duration::from_millis(1));
        };
        let listed = &self.rooms[&SLOT];
        let wanted: Vec<[f32; 12]> = listed.list.iter().map(|room| rows(room.placed)).collect();
        if places != wanted {
            return Err(format!("the rooms are built at {places:?}, not {wanted:?}"));
        }
        let slot = self.slot()?;
        if slot.built != Some((listed.generation, listed.list.len())) || slot.next.is_some() {
            return Err(format!("the area counts as built from {:?}", slot.built));
        }
        let rows = self.wanted();
        if self.traced()? != rows {
            return Err("the traced rows are not those of the rooms as they stand".into());
        }
        self.table_holds(&rows)
    }

    /// Checks that the triangle table keeps places for `rows` alone.
    fn table_holds(&self, rows: &[u8]) -> Result<(), String> {
        let kept = u64::from(self.structures.room_tris.used.allocated_total());
        let wanted = rows.len() as u64 / ROOM_TRI_BYTES;
        if kept == wanted {
            Ok(())
        } else {
            Err(format!(
                "the triangle table keeps places for {kept} triangles, not {wanted}"
            ))
        }
    }
}

/// A room moves twice while its area's structure is half written, once before
/// the area has any structure and once while an older one is traced.
fn moved_while_built() -> Result<String, String> {
    let mut area = Area::new()?;
    let at = |step: &'static str| move |error: String| format!("{step}: {error}");

    area.half_written(&[]).map_err(at("the first build"))?;
    area.turn(30.0);
    area.given_up(&[]).map_err(at("the first move"))?;
    area.built(&[]).map_err(at("after the first move"))?;

    let old = area.traced()?;
    area.turn(60.0);
    if area.wanted() == old {
        return Err("the move changed no row, so there is nothing to see".into());
    }
    area.half_written(&old).map_err(at("the second build"))?;
    area.turn(90.0);
    area.given_up(&old).map_err(at("the second move"))?;
    area.built(&old).map_err(at("after the second move"))?;

    let errors = area.errors.lock().unwrap_or_else(PoisonError::into_inner);
    if !errors.is_empty() {
        return Err(format!("wgpu refused a call: {errors:?}"));
    }
    Ok(format!(
        "a build of {} triangles was given up twice, and each time the rooms were built where they stood in the end",
        2 * TRIANGLES
    ))
}
