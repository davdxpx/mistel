//! LZ4 block decompression, as Switch code modules (NSO) use it for their segments.
//!
//! The output never grows past the size the caller expects, so a hostile block cannot make it allocate more.

/// Why a block does not decompress.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lz4Error(pub String);

fn length(src: &[u8], mut i: usize, mut n: usize) -> Result<(usize, usize), Lz4Error> {
    loop {
        let b = *src.get(i).ok_or_else(|| Lz4Error("the block ends inside a length".into()))?;
        i += 1;
        n = n.saturating_add(b as usize);
        if b != 255 {
            return Ok((i, n));
        }
    }
}

/// The `size` bytes that the LZ4 block `src` holds.
pub fn decompress(src: &[u8], size: usize) -> Result<Vec<u8>, Lz4Error> {
    let fail = |m: &str| Err(Lz4Error(m.into()));
    let mut dst: Vec<u8> = Vec::with_capacity(size.min(src.len().saturating_mul(255)));
    let (mut i, end) = (0usize, src.len());
    while i < end {
        let token = src[i];
        i += 1;
        let mut lit = (token >> 4) as usize;
        if lit == 15 {
            (i, lit) = length(src, i, lit)?;
        }
        if lit > end - i {
            return fail("the block ends inside literals");
        }
        if dst.len() + lit > size {
            return fail("the block is longer than its segment");
        }
        dst.extend_from_slice(&src[i..i + lit]);
        i += lit;
        if i >= end {
            break;
        }
        if i + 2 > end {
            return fail("the block ends inside an offset");
        }
        let off = src[i] as usize | (src[i + 1] as usize) << 8;
        i += 2;
        let mut matched = (token & 15) as usize;
        if matched == 15 {
            (i, matched) = length(src, i, matched)?;
        }
        let matched = matched.saturating_add(4);
        if off == 0 || off > dst.len() {
            return fail("a match points before the start");
        }
        if matched > size - dst.len() {
            return fail("the block is longer than its segment");
        }
        let start = dst.len() - off;
        for k in 0..matched {
            let b = dst[start + k];
            dst.push(b);
        }
    }
    if dst.len() != size {
        return Err(Lz4Error(format!("the block holds {} bytes, the segment {}", dst.len(), size)));
    }
    Ok(dst)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn literals_and_matches() {
        // "abcabcabcabc": 3 literals, then a match of 9 at offset 3.
        let block = [0x35, b'a', b'b', b'c', 3, 0];
        assert_eq!(decompress(&block, 12).unwrap(), b"abcabcabcabc");
        assert!(decompress(&block, 11).is_err());
        assert!(decompress(&[0x10, b'a', 0, 0], 5).is_err());
        assert!(decompress(&[0xF0, 0xFF, 0xFF], 1 << 30).is_err());
    }
}
