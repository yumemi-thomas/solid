//! xxHash32, bit-exact with the JavaScript port that `solid-refresh` and the
//! server-function ids use. Its output is part of frozen contracts (HMR signatures, manifest
//! ids), so it never changes.

const PRIME32_1: u32 = 2654435761;
const PRIME32_2: u32 = 2246822519;
const PRIME32_3: u32 = 3266489917;
const PRIME32_4: u32 = 668265263;
const PRIME32_5: u32 = 374761393;

fn read_u32(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes([
        bytes[offset],
        bytes[offset + 1],
        bytes[offset + 2],
        bytes[offset + 3],
    ])
}

pub fn xxhash32(bytes: &[u8], seed: u32) -> u32 {
    let len = bytes.len();
    let mut offset = 0usize;

    let mut acc = if len >= 16 {
        let mut lanes = [
            seed.wrapping_add(PRIME32_1).wrapping_add(PRIME32_2),
            seed.wrapping_add(PRIME32_2),
            seed,
            seed.wrapping_sub(PRIME32_1),
        ];
        // The JS loop advances one 4-byte lane at a time and gates on the 16-byte-aligned stripe
        // start (`(offset & 0xfffffff0) <= len - 16`).
        let limit = len - 16;
        let mut lane = 0usize;
        while (offset & !15) <= limit {
            let value = read_u32(bytes, offset);
            lanes[lane] = lanes[lane]
                .wrapping_add(value.wrapping_mul(PRIME32_2))
                .rotate_left(13)
                .wrapping_mul(PRIME32_1);
            lane = (lane + 1) & 0x3;
            offset += 4;
        }
        lanes[0]
            .rotate_left(1)
            .wrapping_add(lanes[1].rotate_left(7))
            .wrapping_add(lanes[2].rotate_left(12))
            .wrapping_add(lanes[3].rotate_left(18))
    } else {
        seed.wrapping_add(PRIME32_5)
    };

    acc = acc.wrapping_add(len as u32);
    while offset + 4 <= len {
        acc = acc
            .wrapping_add(read_u32(bytes, offset).wrapping_mul(PRIME32_3))
            .rotate_left(17)
            .wrapping_mul(PRIME32_4);
        offset += 4;
    }
    while offset < len {
        acc = acc
            .wrapping_add(u32::from(bytes[offset]).wrapping_mul(PRIME32_5))
            .rotate_left(11)
            .wrapping_mul(PRIME32_1);
        offset += 1;
    }

    acc ^= acc >> 15;
    acc = acc.wrapping_mul(PRIME32_2);
    acc ^= acc >> 13;
    acc = acc.wrapping_mul(PRIME32_3);
    acc ^ (acc >> 16)
}

#[cfg(test)]
mod tests {
    use super::xxhash32;

    #[test]
    fn matches_known_vectors() {
        assert_eq!(xxhash32(b"", 0), 0x02cc5d05);
        assert_eq!(xxhash32(b"a", 0), 0x550d7456);
        assert_eq!(xxhash32(b"abc", 0), 0x32d153ff);
        assert_eq!(
            xxhash32(b"Nobody inspects the spammish repetition", 0),
            0xe2293b2f
        );
    }
}
