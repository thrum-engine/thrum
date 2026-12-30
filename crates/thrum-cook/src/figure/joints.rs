//! Find a body joint by name and follow its ancestors.
use super::names::words;
use crate::locomotion::Skeleton;

/// The parent of `joint`, but for the origin's.
pub(crate) fn above(skeleton: &Skeleton, joint: usize) -> Option<usize> {
    let parent = skeleton.joints[joint].parent as usize;
    (joint > 0 && parent > 0).then_some(parent)
}

pub(crate) fn named(skeleton: &Skeleton, joint: usize, parts: &[&str]) -> bool {
    let name = skeleton.names[joint].to_lowercase();
    let helper = words(&skeleton.names[joint]).iter().any(|word| {
        matches!(
            &**word,
            "ik" | "ctrl" | "control" | "pole" | "target" | "roll" | "end" | "leaf"
        )
    });
    !helper && parts.iter().any(|part| name.contains(part))
}

/// The spine: joints named for it, each above the next.
pub(super) fn spine(skeleton: &Skeleton) -> Vec<usize> {
    let mut spine: Vec<usize> = Vec::new();
    for joint in 1..skeleton.joints.len() {
        if !named(
            skeleton,
            joint,
            &["spine", "chest", "torso", "neck", "head"],
        ) {
            continue;
        }
        let mut parent = above(skeleton, joint);
        while let (Some(up), Some(last)) = (parent, spine.last()) {
            if up == *last {
                break;
            }
            parent = above(skeleton, up);
        }
        if spine.is_empty() || parent.is_some() {
            spine.push(joint);
        }
    }
    spine
}
