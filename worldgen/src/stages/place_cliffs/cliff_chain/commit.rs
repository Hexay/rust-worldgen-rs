use super::{place, CliffPlacement, Ctx, Socket};
use crate::stagekit::placer::Prefab;
use crate::unity::quat::Quat;
use crate::unity::{self, Vec3};

/// The scoring half of `IL_0387`: recurse if the candidate can carry the chain further, then keep
/// the run only if it strictly beats the incumbent.
#[allow(clippy::too_many_arguments)]
pub(super) fn commit(
    ctx: &Ctx,
    prefabs: &[Prefab],
    candidates: &[usize],
    seed: &mut u32,
    index: usize,
    pos: Vec3,
    rot: Quat,
    scale: Vec3,
    parent_pos: Vec3,
    angle: i32,
    count: i32,
    parent_score: i32,
    parent_socket: Socket,
    can_recurse: bool,
    best: &mut Option<CliffPlacement>,
) {
    let mut count = count;
    let mut score = parent_score + unity::ceil_to_int(unity::distance_2d(parent_pos, pos));

    let next = if can_recurse {
        let deeper = place(
            ctx,
            prefabs,
            candidates,
            seed,
            index,
            pos,
            rot,
            scale,
            angle,
            count,
            score,
            parent_socket,
        );
        if let Some(deeper) = &deeper {
            count = deeper.count;
            score = deeper.score;
        }
        deeper
    } else {
        // A leaf is worth double — the only place the score is not a plain distance sum.
        score *= 2;
        None
    };

    let record = best.get_or_insert_with(CliffPlacement::default);
    // Strict, and against a zeroed record: a child landing on its parent scores 0 and is dropped.
    if record.score < score {
        record.next = next.map(Box::new);
        record.count = count;
        record.score = score;
        record.prefab = Some(index);
        record.pos = pos;
        record.rot = rot;
        record.scale = scale;
    }
}
