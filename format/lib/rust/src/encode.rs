//! Machine code the reader makes itself: override stubs (section 7.5, Appendix A) and `arm64-imm/1` instructions.

use crate::value::Num;

fn le32(words: &[u32]) -> Vec<u8> {
    words.iter().flat_map(|w| w.to_le_bytes()).collect()
}

/// The ARM64 stub at a function's entry: `ret` for "skip", the value moved into x0 and then `ret` for "return".
pub fn arm64_stub(action: &str, value: i128) -> Vec<u8> {
    let ret = 0xD65F_03C0;
    if action == "skip" {
        return le32(&[ret]);
    }
    let v = value as u64;
    if v <= 0xFFFF {
        return le32(&[0xD280_0000 | (v as u32) << 5, ret]);
    }
    let inverted = !v;
    if inverted <= 0xFFFF {
        return le32(&[0x9280_0000 | (inverted as u32) << 5, ret]);
    }
    let mut words = vec![0xD280_0000 | ((v & 0xFFFF) as u32) << 5];
    for hw in 1..4u32 {
        let chunk = ((v >> (16 * hw)) & 0xFFFF) as u32;
        if chunk != 0 {
            words.push(0xF280_0000 | hw << 21 | chunk << 5);
        }
    }
    words.push(ret);
    le32(&words)
}

/// The x86-64 stub: `ret` for "skip", `mov eax/rax, value` and then `ret` for "return".
pub fn x86_64_stub(action: &str, value: i128) -> Vec<u8> {
    if action == "skip" {
        return vec![0xC3];
    }
    let v = value as u64;
    let mut out = Vec::new();
    if v <= 0xFFFF_FFFF {
        out.push(0xB8);
        out.extend_from_slice(&(v as u32).to_le_bytes());
    } else if (v as i64) < 0 && (v as i64) >= -(1i64 << 31) {
        out.extend_from_slice(&[0x48, 0xC7, 0xC0]);
        out.extend_from_slice(&(v as u32).to_le_bytes());
    } else {
        out.extend_from_slice(&[0x48, 0xB8]);
        out.extend_from_slice(&v.to_le_bytes());
    }
    out.push(0xC3);
    out
}

/// Whether Appendix A defines a stub for this architecture.
pub fn has_stub(arch: &str) -> bool {
    arch == "arm64" || arch == "x86-64"
}

/// The stub bytes for this architecture, or None where Appendix A defines none.
pub fn stub(arch: &str, action: &str, value: i128) -> Option<Vec<u8>> {
    match arch {
        "arm64" => Some(arm64_stub(action, value)),
        "x86-64" => Some(x86_64_stub(action, value)),
        _ => None,
    }
}

/// The 8-bit immediate of `fmov` for this value, or None if `fmov` cannot encode it exactly.
pub fn fmov_imm8(value: Num) -> Option<u32> {
    if value.is_bool() {
        return None;
    }
    let v = value.as_f64();
    if v == 0.0 || !v.is_finite() {
        return None;
    }
    let sign = u32::from(v < 0.0);
    let a = v.abs();
    // a = m * 2^e with 1 <= m < 2.
    let e = a.log2().floor() as i32;
    let mut e = e;
    let mut m = a / 2f64.powi(e);
    if m >= 2.0 {
        m /= 2.0;
        e += 1;
    } else if m < 1.0 {
        m *= 2.0;
        e -= 1;
    }
    let m16 = (m - 1.0) * 16.0;
    if !(-3..=4).contains(&e) || m16 != m16.trunc() || !(0.0..=15.0).contains(&m16) {
        return None;
    }
    let bcd = if e >= 1 { (e - 1) as u32 } else { 0b100 | (e + 3) as u32 };
    Some(sign << 7 | bcd << 4 | m16 as u32)
}

/// The size of an `arm64-imm/1` instruction kind, or None for one the extension does not have.
pub fn arm64_imm_size(insn: &str) -> Option<usize> {
    match insn {
        "movz" | "fmov" => Some(4),
        "movz-movk" => Some(8),
        _ => None,
    }
}

/// The instruction bytes of an `encode` table (`arm64-imm/1`), or None if the value does not fit.
pub fn arm64_imm(insn: &str, width: u32, rd: u32, value: Num) -> Option<Vec<u8>> {
    let sf = u32::from(width == 64);
    match insn {
        "movz" => {
            let Num::Int(v) = value else { return None };
            if !(0..=0xFFFF).contains(&v) {
                return None;
            }
            Some(le32(&[sf << 31 | 0x5280_0000 | (v as u32) << 5 | rd]))
        }
        "movz-movk" => {
            let Num::Int(v) = value else { return None };
            if !(0..=0xFFFF_FFFF).contains(&v) {
                return None;
            }
            let (lo, hi) = ((v & 0xFFFF) as u32, (v >> 16) as u32);
            Some(le32(&[sf << 31 | 0x5280_0000 | lo << 5 | rd, sf << 31 | 0x72A0_0000 | hi << 5 | rd]))
        }
        "fmov" => {
            let imm8 = fmov_imm8(value)?;
            let ftype = u32::from(width == 64);
            Some(le32(&[0x1E20_1000 | ftype << 22 | imm8 << 13 | rd]))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stubs_and_immediates() {
        assert_eq!(arm64_stub("skip", 0), vec![0xC0, 0x03, 0x5F, 0xD6]);
        assert_eq!(arm64_stub("return", 1), vec![0x20, 0x00, 0x80, 0xD2, 0xC0, 0x03, 0x5F, 0xD6]);
        assert_eq!(arm64_stub("return", -1).len(), 8);
        assert_eq!(x86_64_stub("return", -1), vec![0x48, 0xC7, 0xC0, 0xFF, 0xFF, 0xFF, 0xFF, 0xC3]);
        assert_eq!(fmov_imm8(Num::Float(1.0)), Some(0x70));
        assert_eq!(fmov_imm8(Num::Float(2.0)), Some(0x00));
        assert_eq!(fmov_imm8(Num::Float(-0.125)), Some(0xC0));
        assert_eq!(fmov_imm8(Num::Float(31.0)), Some(0x3F));
        assert_eq!(fmov_imm8(Num::Float(0.1)), None);
        assert_eq!(fmov_imm8(Num::Int(4)), Some(0x10));
    }
}
