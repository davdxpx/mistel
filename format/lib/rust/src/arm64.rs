//! What the converter needs to know about ARM64 instructions: which ones are relative to their own address, and
//! which of their bytes change when the code moves in another build of the game.

use std::collections::{HashMap, HashSet};

pub fn word(data: &[u8], offset: usize) -> u32 {
    let mut b = [0u8; 4];
    for (k, x) in b.iter_mut().enumerate() {
        *x = data.get(offset + k).copied().unwrap_or(0);
    }
    u32::from_le_bytes(b)
}

fn signed(value: u32, bits: u32) -> i128 {
    let v = value as i128;
    if value & (1 << (bits - 1)) != 0 {
        v - (1i128 << bits)
    } else {
        v
    }
}

/// The address a PC-relative instruction at pc refers to, or None for an instruction that is not PC-relative.
pub fn pc_relative_target(w: u32, pc: i128) -> Option<i128> {
    if w & 0x7C00_0000 == 0x1400_0000 {
        return Some(pc + 4 * signed(w & 0x3FF_FFFF, 26)); // B, BL
    }
    if w & 0xFF00_0010 == 0x5400_0000 || w & 0x7E00_0000 == 0x3400_0000 {
        return Some(pc + 4 * signed((w >> 5) & 0x7FFFF, 19)); // B.cond, CBZ, CBNZ
    }
    if w & 0x7E00_0000 == 0x3600_0000 {
        return Some(pc + 4 * signed((w >> 5) & 0x3FFF, 14)); // TBZ, TBNZ
    }
    if w & 0x3B00_0000 == 0x1800_0000 || w & 0xFF00_0000 == 0xD800_0000 {
        return Some(pc + 4 * signed((w >> 5) & 0x7FFFF, 19)); // LDR (literal), PRFM (literal)
    }
    if w & 0x1F00_0000 == 0x1000_0000 {
        let imm = signed(((w >> 5) & 0x7FFFF) << 2 | (w >> 29) & 3, 21); // ADR, ADRP
        if w & 0x8000_0000 != 0 {
            return Some((pc & !0xFFF) + (imm << 12));
        }
        return Some(pc + imm);
    }
    None
}

pub fn is_adrp(w: u32) -> bool {
    w & 0x9F00_0000 == 0x9000_0000
}

/// The base register of an ADD (immediate) or a load or store with an unsigned 12-bit offset, or None.
fn low12_base(w: u32) -> Option<u32> {
    if w & 0x7F80_0000 == 0x1100_0000 || w & 0x3B00_0000 == 0x3900_0000 {
        Some((w >> 5) & 31)
    } else {
        None
    }
}

/// The offsets in [start, end) whose bytes change when the code moves: the address fields of PC-relative
/// instructions and the low 12 bits of the page offset that follow an ADRP. Code is read in words aligned to 4.
pub fn moving_bytes(data: &[u8], start: usize, end: usize) -> HashSet<usize> {
    let lookback = 32i128;
    let mut moving = HashSet::new();
    let first = ((start as i128 - lookback) & !3).max(0) as usize;
    let mut pages: HashMap<u32, usize> = HashMap::new();
    let stop = (end + 3) & !3;
    let mut off = first;
    while off < stop {
        if off + 4 > data.len() {
            break;
        }
        let w = word(data, off);
        let fields: &[usize] = if is_adrp(w) || w & 0x9F00_0000 == 0x1000_0000 {
            &[0, 1, 2, 3]
        } else if pc_relative_target(w, off as i128).is_some() {
            &[0, 1, 2]
        } else {
            match low12_base(w) {
                Some(base) if pages.contains_key(&base) => {
                    if w & 31 == base {
                        pages.remove(&base); // add x8, x8, #lo or ldr x8, [x8, #lo]: x8 changed
                    }
                    &[1, 2]
                }
                _ => &[],
            }
        };
        if is_adrp(w) {
            pages.insert(w & 31, off);
        }
        for &i in fields {
            if start <= off + i && off + i < end {
                moving.insert(off + i);
            }
        }
        off += 4;
    }
    moving
}

/// Whether bytes written at offset hold a PC-relative instruction whose target lies outside them, so that the same
/// bytes mean something else at another place.
pub fn relative_outside(data: &[u8], offset: usize, length: usize) -> bool {
    if offset % 4 != 0 {
        return false;
    }
    (0..length - length % 4).step_by(4).any(|i| {
        pc_relative_target(word(data, i), (offset + i) as i128)
            .is_some_and(|t| !(offset as i128 <= t && t < (offset + length) as i128))
    })
}
