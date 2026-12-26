//! BVH, the text format of motion capture: a tree of joints with their
//! offsets, then one line of numbers for each frame.

use body_motion::pose::Joint;
use glam::{Quat, Vec3};

use crate::motion::{Bone, Motion};

#[derive(Debug, Clone, Copy)]
enum Channel {
    Move(Vec3),
    Turn(Vec3),
}

struct Read {
    bone: Bone,
    offset: Vec3,
    channels: Vec<Channel>,
}

pub fn read(name: &str, text: &str) -> Result<Motion, String> {
    let mut words = text.split_whitespace();
    let mut next = |what: &str| {
        words
            .next()
            .ok_or_else(|| format!("the file ends where {what} should be"))
    };
    let mut read: Vec<Read> = Vec::new();
    let mut open: Vec<Option<usize>> = Vec::new();
    let mut pending: Option<Option<usize>> = None;
    loop {
        match next("a joint")? {
            "ROOT" | "JOINT" => {
                let parent = open.iter().rev().find_map(|o| *o);
                read.push(Read {
                    bone: Bone {
                        name: next("a name")?.into(),
                        parent,
                        rest: Joint::IDENTITY,
                    },
                    offset: Vec3::ZERO,
                    channels: Vec::new(),
                });
                pending = Some(Some(read.len() - 1));
            }
            "End" => {
                next("Site")?;
                pending = Some(None);
            }
            "{" => open.push(pending.take().unwrap_or(None)),
            "}" => {
                open.pop();
            }
            "OFFSET" => {
                let mut v = [0.0f32; 3];
                for v in &mut v {
                    *v = next("an offset")?
                        .parse()
                        .map_err(|_| "an offset is no number")?;
                }
                if let Some(Some(joint)) = open.last() {
                    read[*joint].offset = Vec3::from_array(v);
                }
            }
            "CHANNELS" => {
                let count: usize = next("a count")?
                    .parse()
                    .map_err(|_| "CHANNELS without a count")?;
                for _ in 0..count {
                    let word = next("a channel")?;
                    let axis = match word.as_bytes().first() {
                        Some(b'X') => Vec3::X,
                        Some(b'Y') => Vec3::Y,
                        Some(b'Z') => Vec3::Z,
                        _ => return Err(format!("unknown channel {word}")),
                    };
                    let channel = if word.ends_with("position") {
                        Channel::Move(axis)
                    } else {
                        Channel::Turn(axis)
                    };
                    if let Some(Some(joint)) = open.last() {
                        read[*joint].channels.push(channel);
                    }
                }
            }
            "MOTION" => break,
            _ => {}
        }
    }
    next("Frames:")?;
    let count: usize = next("the number of frames")?
        .parse()
        .map_err(|_| "Frames: without a number")?;
    next("Frame")?;
    next("Time:")?;
    let step: f32 = next("the frame time")?
        .parse()
        .map_err(|_| "Frame Time: without a number")?;
    let mut frames = Vec::with_capacity(count);
    let pose = |values: &mut dyn FnMut() -> Result<f32, String>| -> Result<Vec<Joint>, String> {
        let mut joints: Vec<Joint> = Vec::with_capacity(read.len());
        for r in &read {
            let (mut at, mut turn) = (r.offset, Quat::IDENTITY);
            let moves = r.channels.iter().any(|c| matches!(c, Channel::Move(_)));
            if moves {
                at = Vec3::ZERO;
            }
            for channel in &r.channels {
                let value = values()?;
                match channel {
                    Channel::Move(axis) => at += *axis * value,
                    Channel::Turn(axis) => turn *= Quat::from_axis_angle(*axis, value.to_radians()),
                }
            }
            let local = Joint {
                at,
                turn: turn.normalize(),
            };
            joints.push(r.bone.parent.map_or(local, |p| joints[p].then(local)));
        }
        Ok(joints)
    };
    for _ in 0..count {
        let mut value = || -> Result<f32, String> {
            next("a frame")?
                .parse::<f32>()
                .map_err(|_| "a frame holds a word that is no number".to_string())
        };
        frames.push(pose(&mut value)?);
    }
    // At rest every turn is 0 and every joint is at its offset.
    let mut rest: Vec<Joint> = Vec::new();
    for r in &read {
        let local = Joint {
            at: r.offset,
            turn: Quat::IDENTITY,
        };
        rest.push(r.bone.parent.map_or(local, |p| rest[p].then(local)));
    }
    let bones = read
        .into_iter()
        .zip(rest)
        .map(|(r, rest)| Bone { rest, ..r.bone })
        .collect();
    if frames.is_empty() {
        return Err("no frames".into());
    }
    Ok(Motion {
        name: name.into(),
        step,
        bones,
        rested: true,
        frames,
    })
}
