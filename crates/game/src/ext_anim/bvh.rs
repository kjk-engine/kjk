//! Biovision Hierarchy (`.bvh`) parser for CMU MoCap, Bandai Namco CC0,
//! Blender, and Mixamo→BVH humanoid clips.

use glam::{Quat, Vec3};

use super::{Frame, SourceBone, SourceClip};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Channel {
    XPos,
    YPos,
    ZPos,
    XRot,
    YRot,
    ZRot,
}

impl Channel {
    fn parse(token: &str) -> Result<Channel, String> {
        match token.to_ascii_lowercase().as_str() {
            "xposition" => Ok(Channel::XPos),
            "yposition" => Ok(Channel::YPos),
            "zposition" => Ok(Channel::ZPos),
            "xrotation" => Ok(Channel::XRot),
            "yrotation" => Ok(Channel::YRot),
            "zrotation" => Ok(Channel::ZRot),
            other => Err(format!("unknown BVH channel '{other}'")),
        }
    }
}

/// Parses a BVH text document into a [`SourceClip`].
pub fn parse(text: &str, clip_name: &str) -> Result<SourceClip, String> {
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    let first = lines.next().ok_or("empty BVH file")?;
    if !first.eq_ignore_ascii_case("HIERARCHY") {
        return Err(format!("expected HIERARCHY, found '{first}'"));
    }

    let mut bones: Vec<SourceBone> = Vec::new();
    let mut bone_channels: Vec<Vec<Channel>> = Vec::new();
    let mut stack: Vec<usize> = Vec::new();
    let mut in_end_site = false;
    let mut end_site_depth = 0usize;
    let mut motion_started = false;

    for line in lines.by_ref() {
        if line.eq_ignore_ascii_case("MOTION") {
            motion_started = true;
            break;
        }
        if in_end_site {
            if line == "{" {
                end_site_depth += 1;
            } else if line == "}" {
                end_site_depth = end_site_depth.saturating_sub(1);
                if end_site_depth == 0 {
                    in_end_site = false;
                }
            } else if let Some(rest) = strip_prefix_ci(line, "OFFSET") {
                if let Some(&parent) = stack.last() {
                    let offset = parse_vec3(rest)?;
                    bones[parent].end_offset = Some(offset);
                }
            }
            continue;
        }

        if let Some(name) = strip_prefix_ci(line, "ROOT").or_else(|| strip_prefix_ci(line, "JOINT"))
        {
            let parent = stack.last().copied();
            let idx = bones.len();
            bones.push(SourceBone {
                name: name.trim().to_string(),
                parent,
                rest_local: Frame::IDENTITY,
                end_offset: None,
            });
            bone_channels.push(Vec::new());
            stack.push(idx);
        } else if line.to_ascii_lowercase().starts_with("end site") {
            in_end_site = true;
            end_site_depth = 0;
        } else if line == "{" {
            // Opening brace for the bone already pushed on `stack`.
        } else if line == "}" {
            stack.pop();
        } else if let Some(rest) = strip_prefix_ci(line, "OFFSET") {
            let &cur = stack.last().ok_or("OFFSET outside bone")?;
            bones[cur].rest_local.position = parse_vec3(rest)?;
        } else if let Some(rest) = strip_prefix_ci(line, "CHANNELS") {
            let &cur = stack.last().ok_or("CHANNELS outside bone")?;
            let mut parts = rest.split_whitespace();
            let count: usize = parts
                .next()
                .ok_or("missing CHANNELS count")?
                .parse()
                .map_err(|_| format!("invalid CHANNELS count in '{line}'"))?;
            let mut chans = Vec::with_capacity(count);
            for tok in parts.take(count) {
                chans.push(Channel::parse(tok)?);
            }
            if chans.len() != count {
                return Err(format!(
                    "bone '{}': declared {count} channels but found {}",
                    bones[cur].name,
                    chans.len()
                ));
            }
            bone_channels[cur] = chans;
        }
    }

    if !motion_started {
        return Err("missing MOTION section in BVH".into());
    }
    if bones.is_empty() {
        return Err("BVH hierarchy has no bones".into());
    }

    let mut declared_frames: Option<usize> = None;
    let mut frame_time: f32 = 1.0 / 30.0;
    let mut raw_frames: Vec<Vec<f32>> = Vec::new();
    let total_channels: usize = bone_channels.iter().map(Vec::len).sum();

    for line in lines {
        if let Some(rest) = strip_prefix_ci(line, "Frames:") {
            declared_frames = Some(
                rest.trim()
                    .parse()
                    .map_err(|_| format!("invalid Frames line '{line}'"))?,
            );
        } else if let Some(rest) = strip_prefix_ci(line, "Frame Time:") {
            frame_time = rest
                .trim()
                .parse()
                .map_err(|_| format!("invalid Frame Time line '{line}'"))?;
        } else {
            let vals: Result<Vec<f32>, _> =
                line.split_whitespace().map(str::parse::<f32>).collect();
            let vals = vals.map_err(|_| format!("invalid float in BVH motion line '{line}'"))?;
            if vals.is_empty() {
                continue;
            }
            if vals.len() < total_channels {
                return Err(format!(
                    "BVH motion frame has {} values, expected {total_channels}",
                    vals.len()
                ));
            }
            raw_frames.push(vals);
        }
    }

    if let Some(expected) = declared_frames
        && raw_frames.len() > expected
    {
        raw_frames.truncate(expected);
    }
    if raw_frames.is_empty() {
        return Err("BVH MOTION section has no frame rows".into());
    }
    if frame_time <= 0.0 || !frame_time.is_finite() {
        frame_time = 1.0 / 30.0;
    }

    let mut times = Vec::with_capacity(raw_frames.len());
    let mut frames = Vec::with_capacity(raw_frames.len());
    for (frame_idx, row) in raw_frames.iter().enumerate() {
        times.push(frame_idx as f32 * frame_time);
        let mut cursor = 0usize;
        let mut locals = Vec::with_capacity(bones.len());
        for (bone_idx, chans) in bone_channels.iter().enumerate() {
            let mut pos = bones[bone_idx].rest_local.position;
            let mut has_pos = [false; 3];
            let mut pos_val = Vec3::ZERO;
            let mut rot = Quat::IDENTITY;
            for &ch in chans {
                let v = row[cursor];
                cursor += 1;
                match ch {
                    Channel::XPos => {
                        pos_val.x = v;
                        has_pos[0] = true;
                    }
                    Channel::YPos => {
                        pos_val.y = v;
                        has_pos[1] = true;
                    }
                    Channel::ZPos => {
                        pos_val.z = v;
                        has_pos[2] = true;
                    }
                    // BVH applies Euler rotations in channel order (intrinsic
                    // / local-axis multiplication: R = R_1 * R_2 * R_3).
                    Channel::XRot => {
                        rot = (rot * Quat::from_rotation_x(v.to_radians())).normalize()
                    }
                    Channel::YRot => {
                        rot = (rot * Quat::from_rotation_y(v.to_radians())).normalize()
                    }
                    Channel::ZRot => {
                        rot = (rot * Quat::from_rotation_z(v.to_radians())).normalize()
                    }
                }
            }
            if has_pos[0] {
                pos.x = pos_val.x;
            }
            if has_pos[1] {
                pos.y = pos_val.y;
            }
            if has_pos[2] {
                pos.z = pos_val.z;
            }
            locals.push(Frame {
                rotation: rot,
                position: pos,
            });
        }
        frames.push(locals);
    }

    Ok(SourceClip {
        name: clip_name.to_ascii_lowercase(),
        bones,
        times,
        frames,
    })
}

fn strip_prefix_ci<'a>(line: &'a str, prefix: &str) -> Option<&'a str> {
    if line.len() >= prefix.len() && line[..prefix.len()].eq_ignore_ascii_case(prefix) {
        let rest = &line[prefix.len()..];
        if rest.is_empty() || rest.starts_with(char::is_whitespace) || prefix.ends_with(':') {
            return Some(rest.trim());
        }
    }
    None
}

fn parse_vec3(s: &str) -> Result<Vec3, String> {
    let parts: Vec<&str> = s.split_whitespace().collect();
    if parts.len() < 3 {
        return Err(format!("expected 3 floats in '{s}'"));
    }
    let x: f32 = parts[0]
        .parse()
        .map_err(|_| format!("invalid float '{}'", parts[0]))?;
    let y: f32 = parts[1]
        .parse()
        .map_err(|_| format!("invalid float '{}'", parts[1]))?;
    let z: f32 = parts[2]
        .parse()
        .map_err(|_| format!("invalid float '{}'", parts[2]))?;
    Ok(Vec3::new(x, y, z))
}
