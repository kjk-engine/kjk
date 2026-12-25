//! The probes of the rooms' merged structures and of the table with their
//! triangles' surfaces (`settle_rooms`, `room_table`). They run on wgpu's
//! empty backend, which keeps buffers in main memory and builds and draws
//! nothing, so they need no graphics card. They therefore check what kjk
//! hands to the graphics card, and not what a ray hits.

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
const NEIGHBOUR: StreamSlot = StreamSlot(2);

/// How long the thread that packs the rows may take.
const PATIENCE: Duration = Duration::from_secs(60);

/// `kjk sim probes --only "ray tracing rooms"`.
pub fn room_probes() -> sim::probe::Checks {
    let mut checks = moved_room_probes();
    checks.extend(room_table_probes());
    checks
}

/// The part of `room_probes` that is the approved test `ray_room_table`.
pub fn room_table_probes() -> sim::probe::Checks {
    vec![
        (
            "a table that grows keeps its rows and writes no more in a frame",
            grown_table(),
        ),
        (
            "rooms get their surfaces once the graphics card has memory again",
            refused_table(),
        ),
        (
            "rooms whose new structure is refused keep the old one",
            refused_structure(),
        ),
        ("a table stays as small as a shader can read", bound_table()),
    ]
}

/// The part of `room_probes` that is the approved test `ray_rooms_moved`.
pub fn moved_room_probes() -> sim::probe::Checks {
    vec![(
        "a room that moves while its structure is built ends up where it moved to",
        moved_while_built(),
    )]
}

/// The rooms of an area and of its neighbour, and what `build` keeps to call
/// `settle_rooms`.
struct Area {
    world: World,
    device: RenderDevice,
    queue: RenderQueue,
    /// The errors that no call caught.
    errors: Arc<Mutex<Vec<String>>>,
    structures: RayStructures,
    rooms: BTreeMap<StreamSlot, SlotRoomList>,
    /// The most rooms in one structure.
    per: usize,
}

impl Area {
    /// An area whose slots have rooms of so many triangles each.
    fn new(slots: &[(StreamSlot, &[u32])], per: usize) -> Result<Area, String> {
        Area::with_binding(slots, per, None)
    }

    /// `new`, on a graphics card whose shaders read at most `binding` bytes of
    /// one buffer.
    fn with_binding(
        slots: &[(StreamSlot, &[u32])],
        per: usize,
        binding: Option<u64>,
    ) -> Result<Area, String> {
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
        let mut limits = adapter.limits();
        if let Some(binding) = binding {
            limits.max_storage_buffer_binding_size = binding;
        }
        let (device, queue) =
            bevy::tasks::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
                label: Some("ray_structures probe"),
                required_features: wgpu::Features::EXPERIMENTAL_RAY_QUERY,
                required_limits: limits,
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
        let count: usize = slots.iter().map(|(_, rooms)| rooms.len()).sum();
        let ids: Vec<AssetId<Mesh>> = (0..count as u128)
            .map(|n| AssetId::Uuid {
                uuid: bevy::asset::uuid::Uuid::from_u128(n + 1),
            })
            .collect();
        let mut layouts = MeshVertexBufferLayouts::default();
        let mut meshes = RenderAssets::<RenderMesh>::default();
        for &id in &ids {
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
            extracted: ids.iter().map(|&id| (id, mesh.clone())).collect(),
            ..default()
        });
        world.init_resource::<MeshAllocator>();
        world
            .run_system_once(allocate_and_free_meshes)
            .map_err(|error| error.to_string())?;

        let mut ids = ids.into_iter();
        let mut rooms = BTreeMap::new();
        for &(slot, triangles) in slots {
            let list = triangles
                .iter()
                .zip(&mut ids)
                .zip(0..)
                .map(|((&triangles, mesh), room)| RoomDraw {
                    mesh,
                    placed: Mat4::IDENTITY,
                    room,
                    // Every triangle has another colour, so that rows in a
                    // wrong place show.
                    tris: Some(Arc::new(
                        (0..triangles)
                            .map(|n| RayTriLocal {
                                albedo_flags: u32::from(room) << 24 | n,
                                emissive_rgb9e5: slot.0,
                                local_normal: [1.0, 0.0, 0.0],
                                corner_light: [n; 3],
                            })
                            .collect(),
                    )),
                })
                .collect();
            rooms.insert(
                slot,
                SlotRoomList {
                    generation: 1,
                    list,
                },
            );
        }
        let structures =
            make_structures(&device, &queue).ok_or("the empty backend made no structures")?;
        Ok(Area {
            world,
            device,
            queue,
            errors,
            structures,
            rooms,
            per,
        })
    }

    /// Turns an area's last room by `degrees` about the upright axis and
    /// moves it as many units, as `gather_rooms` lists a room that moved. The
    /// turn changes the normals in the room's rows.
    fn turn(&mut self, slot: StreamSlot, degrees: f32) {
        if let Some(rooms) = self.rooms.get_mut(&slot)
            && let Some(room) = rooms.list.last_mut()
        {
            rooms.generation += 1;
            room.placed = Mat4::from_rotation_translation(
                Quat::from_rotation_y(degrees.to_radians()),
                Vec3::X * degrees,
            );
        }
    }

    /// One frame of `settle_rooms`. Returns the places of the rooms of each
    /// structure of `SLOT` that the frame builds.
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
            (frame, self.per, false),
            (
                self.world.resource::<RenderAssets<RenderMesh>>(),
                self.world.resource::<MeshAllocator>(),
            ),
            (&self.device, &self.queue),
            (room_geoms, room_tris),
        )
        .into_iter()
        .filter(|&(slot, ..)| slot == SLOT)
        .map(|(_, _, inputs)| inputs.iter().map(|input| input.placed).collect())
        .collect()
    }

    fn slot(&self, slot: StreamSlot) -> Result<&SlotMergedRooms, String> {
        self.structures
            .merged_rooms
            .slots
            .get(&slot)
            .ok_or_else(|| "the area has no entry".into())
    }

    /// What the graphics card's table holds for the rooms traced in `slot`,
    /// one room after another. Empty while a structure has no rows there.
    fn traced(&self, slot: StreamSlot) -> Result<Vec<u8>, String> {
        let table = &self.structures.room_tris;
        let mut ranges = Vec::new();
        for part in &self.slot(slot)?.parts {
            let Some(first) = table.first(part.rows) else {
                return Ok(Vec::new());
            };
            for room in &part.rooms {
                let byte = |triangle: u32| u64::from(triangle) * room_table::ROW_BYTES;
                ranges.push(byte(first + room.first)..byte(first + room.first + room.count));
            }
        }
        if ranges.is_empty() {
            return Ok(Vec::new());
        }
        let device = self.device.wgpu_device();
        let size = table.buffer().size();
        let copy = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("room table probe"),
            size,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&default());
        encoder.copy_buffer_to_buffer(table.buffer(), 0, &copy, 0, size);
        self.queue.submit([encoder.finish()]);
        copy.map_async(wgpu::MapMode::Read, .., |_| {});
        device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|error| error.to_string())?;
        let bytes = copy
            .get_mapped_range(..)
            .map_err(|error| error.to_string())?;
        Ok(ranges
            .into_iter()
            .flat_map(|range| bytes[range.start as usize..range.end as usize].to_vec())
            .collect())
    }

    /// The rows for the rooms of `slot` as they are listed now.
    fn wanted(&self, slot: StreamSlot) -> Vec<u8> {
        pack_rooms(&self.rooms[&slot].list).bytes
    }

    /// Runs frames until `done`. `each` is checked after every one of them.
    fn until(
        &mut self,
        what: &str,
        mut done: impl FnMut(&Area) -> Result<bool, String>,
        mut each: impl FnMut(&Area) -> Result<(), String>,
    ) -> Result<Vec<Vec<[f32; 12]>>, String> {
        let begun = Instant::now();
        let mut built = Vec::new();
        loop {
            built.extend(self.frame());
            if done(self)? {
                return Ok(built);
            }
            each(self)?;
            if begun.elapsed() > PATIENCE {
                return Err(format!("{what} did not happen"));
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Runs frames until some rows of a new structure of `SLOT` are written.
    /// `traced` must be traced in each of them.
    fn half_written(&mut self, traced: &[u8]) -> Result<(), String> {
        self.until(
            "a write of the new rows",
            |area| {
                let next = area.slot(SLOT)?.next.as_ref();
                Ok(area.structures.room_tris.wrote > 0
                    && next.is_some_and(|next| matches!(next.step, RoomStep::Write(..))))
            },
            |_| Ok(()),
        )?;
        self.traces(SLOT, traced)
    }

    fn traces(&self, slot: StreamSlot, rows: &[u8]) -> Result<(), String> {
        if self.traced(slot)? == rows {
            Ok(())
        } else {
            Err("the traced rows are not those of the rooms as they stood".into())
        }
    }

    /// Checks that the build under way is given up in the frame after a room
    /// moved, and that no other one begins until the rooms have stood still
    /// for `STABLE_FRAMES` frames. `traced` must be traced meanwhile, and it
    /// alone may keep a place in the triangle table.
    fn given_up(&mut self, traced: &[u8]) -> Result<(), String> {
        for still in 0..STABLE_FRAMES {
            let built = self.frame();
            if self.slot(SLOT)?.next.is_some() || !built.is_empty() {
                return Err(format!(
                    "a structure is being built {still} frames after the room moved"
                ));
            }
            self.traces(SLOT, traced)?;
            self.table_holds(traced.len())?;
        }
        Ok(())
    }

    /// Runs frames until the area counts as built, and checks that it is
    /// built where the rooms are listed now, with their rows.
    fn built(&mut self) -> Result<(), String> {
        let listed = self.rooms[&SLOT].clone();
        let whole = Some((listed.generation, listed.list.len()));
        let built = self.until(
            "the build",
            |area| Ok(area.slot(SLOT)?.built == whole),
            |_| Ok(()),
        )?;
        let places: Vec<[f32; 12]> = built.into_iter().flatten().collect();
        let wanted: Vec<[f32; 12]> = listed.list.iter().map(|room| rows(room.placed)).collect();
        if places != wanted {
            return Err(format!("the rooms are built at {places:?}, not {wanted:?}"));
        }
        let rows = self.wanted(SLOT);
        self.traces(SLOT, &rows)
    }

    /// Checks that the triangle table keeps places for `bytes` of rows alone.
    fn table_holds(&self, bytes: usize) -> Result<(), String> {
        let kept = u64::from(self.structures.room_tris.placed());
        let wanted = bytes as u64 / room_table::ROW_BYTES;
        if kept == wanted {
            Ok(())
        } else {
            Err(format!(
                "the triangle table keeps places for {kept} triangles, not {wanted}"
            ))
        }
    }

    fn no_errors(&self) -> Result<(), String> {
        let errors = self.errors.lock().unwrap_or_else(PoisonError::into_inner);
        if errors.is_empty() {
            Ok(())
        } else {
            Err(format!("wgpu refused a call: {errors:?}"))
        }
    }
}

fn at(step: &'static str) -> impl Fn(String) -> String {
    move |error| format!("{step}: {error}")
}

/// A room moves twice while its area's structure is half written, once before
/// the area has any structure and once while an older one is traced.
fn moved_while_built() -> Result<String, String> {
    let mut area = Area::new(&[(SLOT, &[100_000, 100_000])], GEOMETRIES)?;
    area.half_written(&[]).map_err(at("the first build"))?;
    area.turn(SLOT, 30.0);
    area.given_up(&[]).map_err(at("the first move"))?;
    area.built().map_err(at("after the first move"))?;

    let old = area.traced(SLOT)?;
    area.turn(SLOT, 60.0);
    if area.wanted(SLOT) == old {
        return Err("the move changed no row, so there is nothing to see".into());
    }
    area.half_written(&old).map_err(at("the second build"))?;
    area.turn(SLOT, 90.0);
    area.given_up(&old).map_err(at("the second move"))?;
    area.built().map_err(at("after the second move"))?;
    area.table_holds(area.wanted(SLOT).len())?;
    area.no_errors()?;
    Ok("a build of 200000 triangles was given up twice, and each time the rooms were built where they stood in the end".into())
}

/// An area and its neighbour have two structures each. Their 400,000
/// triangles are more than the table holds at first, so it grows while rows
/// are in it and while others are being written.
fn grown_table() -> Result<String, String> {
    let rooms: &[u32] = &[100_000, 100_000];
    let mut area = Area::new(&[(SLOT, rooms), (NEIGHBOUR, rooms)], 1)?;
    let mut frames = 0;
    let mut most = 0;
    area.until(
        "both builds",
        |area| {
            let wrote = area.structures.room_tris.wrote;
            frames += u32::from(wrote > 0);
            most = most.max(wrote);
            Ok(area.slot(SLOT)?.built.is_some() && area.slot(NEIGHBOUR)?.built.is_some())
        },
        |_| Ok(()),
    )?;
    if most > room_table::ROWS_PER_FRAME {
        return Err(format!("{most} triangles were written in one frame"));
    }
    for slot in [SLOT, NEIGHBOUR] {
        area.traces(slot, &area.wanted(slot))?;
    }
    area.no_errors()?;
    Ok(format!(
        "400000 triangles were written in {frames} frames, at most {most} in one"
    ))
}

/// The graphics card refuses every larger table. An area of two structures
/// is then built with the surfaces of the first alone. It gets the others
/// when the refusals end, and they end once while the second structure is
/// still being built. An area that fits in the table's own size keeps its
/// surfaces through a move, although old and new rows do not fit together.
fn refused_table() -> Result<String, String> {
    for during_build in [false, true] {
        let mut area = Area::new(&[(SLOT, &[100_000, 100_000, 10])], 1)?;
        area.structures.room_tris.refuse = true;
        if during_build {
            area.until(
                "the second structure",
                |area| {
                    let next = area.slot(SLOT)?.next.as_ref();
                    Ok(next.is_some_and(|next| next.parts.len() == 2))
                },
                |_| Ok(()),
            )?;
        } else {
            area.until(
                "the build without memory",
                |area| Ok(area.slot(SLOT)?.built.is_some()),
                |_| Ok(()),
            )?;
            area.traces(SLOT, &[])?;
        }
        area.structures.room_tris.refuse = false;
        let wanted = area.wanted(SLOT);
        area.until(
            "the return of the surfaces",
            |area| Ok(area.traced(SLOT)? == wanted),
            |_| Ok(()),
        )?;
        area.no_errors()?;
    }

    let mut area = Area::new(&[(SLOT, &[50_000, 50_000])], GEOMETRIES)?;
    area.structures.room_tris.refuse = true;
    area.built().map_err(at("the area that fits"))?;
    area.turn(SLOT, 30.0);
    let wanted = area.wanted(SLOT);
    area.until(
        "the surfaces after the move",
        |area| Ok(area.traced(SLOT)? == wanted),
        |_| Ok(()),
    )?;
    area.no_errors()?;
    Ok(
        "the surfaces came back after the refusals, and without a larger table where they fit"
            .into(),
    )
}

/// A shader can read 262,144 triangles. An area of 200,000 fits, but not
/// beside its old rows after a room moved. It gets their place then.
fn bound_table() -> Result<String, String> {
    let binding = 262_144 * room_table::ROW_BYTES;
    let mut area = Area::with_binding(&[(SLOT, &[100_000, 100_000])], GEOMETRIES, Some(binding))?;
    area.built().map_err(at("the first build"))?;
    area.turn(SLOT, 30.0);
    let wanted = area.wanted(SLOT);
    area.until(
        "the surfaces after the move",
        |area| Ok(area.traced(SLOT)? == wanted),
        |area| {
            let size = area.structures.room_tris.buffer().size();
            (size <= binding)
                .then_some(())
                .ok_or(format!("the table has {size} bytes, more than {binding}"))
        },
    )?;
    area.no_errors()?;
    Ok("the table kept to the limit, and the moved rooms got the old rows' place".into())
}

/// A mesh leaves the graphics card while its area's new structure is being
/// built, so that the structure cannot be made. The old one is traced until
/// the mesh is back.
fn refused_structure() -> Result<String, String> {
    let mut area = Area::new(&[(SLOT, &[70_000, 10])], GEOMETRIES)?;
    area.built().map_err(at("the first build"))?;
    let old = area.traced(SLOT)?;
    area.turn(SLOT, 30.0);
    area.half_written(&old).map_err(at("the second build"))?;
    let lost = area.rooms[&SLOT].list[1].mesh;
    let mut meshes = area.world.resource_mut::<RenderAssets<RenderMesh>>();
    let mesh = meshes.remove(lost).ok_or("the mesh is not there")?;
    area.until(
        "the refusal",
        |area| Ok(area.slot(SLOT)?.next.is_none()),
        |_| Ok(()),
    )?;
    // Long enough for another try without the mesh.
    for _ in 0..3 * STABLE_FRAMES {
        area.frame();
        area.traces(SLOT, &old).map_err(at("after the refusal"))?;
    }
    area.table_holds(old.len())?;
    area.world
        .resource_mut::<RenderAssets<RenderMesh>>()
        .insert(lost, mesh);
    area.built().map_err(at("after the mesh came back"))?;
    area.no_errors()?;
    Ok("the old structure was traced until the new one was whole".into())
}
