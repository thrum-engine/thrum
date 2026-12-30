//! The heaped profile mip pyramid, including the occupancy for each brick.
use super::layout::Word;
use thrum_cloud_model::{HEAPED_PLUME_PROFILES, HEAPED_PLUME_SIDE};

// Each mip is averaged from base texels with a zero border, but for the base plane, which a heap
// stands on. The box's extent stays fixed at each level.
pub(super) const SIDES: [usize; 4] = [
    HEAPED_PLUME_SIDE,
    1 + ((HEAPED_PLUME_SIDE - 1) >> 1),
    1 + ((HEAPED_PLUME_SIDE - 1) >> 2),
    1 + ((HEAPED_PLUME_SIDE - 1) >> 3),
];

pub(super) struct ProfileMips {
    pub(super) words: Vec<Word>,
    pub(super) occupancy: u32,
}

pub(super) fn profile_mips() -> &'static ProfileMips {
    static MIPS: std::sync::OnceLock<ProfileMips> = std::sync::OnceLock::new();
    MIPS.get_or_init(|| {
        let side = HEAPED_PLUME_SIDE;
        let mut bytes = Vec::new();
        let mut masks = Vec::new();
        for profile in HEAPED_PLUME_PROFILES.chunks_exact(side.pow(3)) {
            bytes.extend_from_slice(profile);
            masks.push(profile_occupancy(profile, side));
            for (level, &mip_side) in SIDES.iter().enumerate().skip(1) {
                let start = bytes.len();
                let scale = 1 << level;
                let radius = scale / 2;
                for y in 0..mip_side {
                    for z in 0..mip_side {
                        for x in 0..mip_side {
                            let edge = |v| v == 0 || v + 1 == mip_side;
                            if edge(x) || edge(z) || y + 1 == mip_side {
                                bytes.push(0);
                                continue;
                            }
                            let mut sum = 0;
                            for sy in (y * scale).saturating_sub(radius)..y * scale + radius {
                                for sz in z * scale - radius..z * scale + radius {
                                    for sx in x * scale - radius..x * scale + radius {
                                        sum += usize::from(profile[(sy * side + sz) * side + sx]);
                                    }
                                }
                            }
                            let rows = if y == 0 { radius } else { scale };
                            let average = sum / (rows * scale * scale);
                            bytes.push(u8::try_from(average).expect("byte average"));
                        }
                    }
                }
                masks.push(profile_occupancy(&bytes[start..], mip_side));
            }
        }
        bytes.resize(bytes.len().next_multiple_of(16), 0);
        let occupancy = u32::try_from(bytes.len() / 16).expect("profile sizes are fixed");
        let mut words: Vec<_> = bytes
            .as_chunks::<16>()
            .0
            .iter()
            .map(|bytes| {
                std::array::from_fn(|i| {
                    u32::from_le_bytes(bytes[i * 4..i * 4 + 4].try_into().expect("four bytes"))
                })
            })
            .collect();
        words.extend(
            masks
                .as_chunks::<2>()
                .0
                .iter()
                .map(|[a, b]| [a[0], a[1], b[0], b[1]]),
        );
        ProfileMips { words, occupancy }
    })
}

/// Bytes of every profile's base and filtered mips, profile after profile,
/// packed sixteen to a word. The fill addresses a profile's mips from its base.
pub(super) fn profile_mip_words() -> &'static [Word] {
    let mips = profile_mips();
    &mips.words[..mips.occupancy as usize]
}

/// Bytes from one profile's base to the next, across its four mips.
pub(super) const PROFILE_STRIDE: usize =
    SIDES[0].pow(3) + SIDES[1].pow(3) + SIDES[2].pow(3) + SIDES[3].pow(3);

/// Every profile's filtered mips stacked in one 3D texture for hardware
/// trilinear reads. Mip `m` of profile `p` occupies x and z rows below its
/// side and the layers from `MIP_ATLAS_BASES[m] + p * side`. Returns the
/// bytes and the extent; the unused texels are zero.
pub(super) fn profile_mip_atlas() -> (Vec<u8>, [u32; 3]) {
    let side = HEAPED_PLUME_SIDE;
    let count = HEAPED_PLUME_PROFILES.len() / side.pow(3);
    let mips = profile_mips();
    let bytes: Vec<u8> = mips.words[..mips.occupancy as usize]
        .iter()
        .flat_map(|word| word.iter().flat_map(|w| w.to_le_bytes()))
        .collect();
    let per_profile: usize = SIDES.iter().map(|s| s.pow(3)).sum();
    let depth: usize = SIDES.iter().map(|s| s * count).sum();
    let mut atlas = vec![0u8; side * side * depth];
    let mut base = 0;
    for (level, &mip_side) in SIDES.iter().enumerate() {
        let first: usize = SIDES[..level].iter().map(|s| s.pow(3)).sum();
        for profile in 0..count {
            let source = &bytes[profile * per_profile + first..][..mip_side.pow(3)];
            for y in 0..mip_side {
                for z in 0..mip_side {
                    let from = (y * mip_side + z) * mip_side;
                    let to = ((base + profile * mip_side + y) * side + z) * side;
                    atlas[to..to + mip_side].copy_from_slice(&source[from..from + mip_side]);
                }
            }
        }
        base += mip_side * count;
    }
    let extent = [side, side, depth].map(|v| u32::try_from(v).expect("atlas extent"));
    (atlas, extent)
}

// 4^3 bricks in profile coordinates. Include both trilinear endpoints
// at each brick boundary. Build after baking the warp, and separately for
// each filtered mip, whose interpolation can reach beyond a base brick.
fn profile_occupancy(voxels: &[u8], side: usize) -> [u32; 2] {
    let mut mask = [0; 2];
    let intervals = side - 1;
    for brick in 0..64 {
        let [x, z, y] = [brick % 4, brick / 4 % 4, brick / 16]
            .map(|axis| axis * intervals / 4..=((axis + 1) * intervals).div_ceil(4));
        if y.into_iter().any(|j| {
            z.clone().any(|k| {
                let row = (j * side + k) * side;
                voxels[row + *x.start()..=row + *x.end()]
                    .iter()
                    .any(|&v| v != 0)
            })
        }) {
            mask[brick / 32] |= 1 << (brick % 32);
        }
    }
    mask
}
