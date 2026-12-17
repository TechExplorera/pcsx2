// SPDX-FileCopyrightText: 2002-2026 PCSX2 Dev Team
// SPDX-License-Identifier: GPL-3.0+

//! LZ4 block decoder (safe, no dependencies).
//!
//! Behaves like `LZ4_decompress_safe_partial(src, dst, src_len, dst.len(),
//! dst.len())`, which the C++ CSO reader used: decoding stops as soon as the
//! output is full. ZSO and CSOv2 blocks can be followed by alignment padding
//! inside the same index span, and a strict decoder would reject that
//! padding as a malformed sequence.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lz4Error {
    /// The input ended in the middle of a sequence.
    Truncated,
    /// A match points before the start of the output.
    BadOffset,
}

/// Reads an LZ4 extended length (bytes of 255 followed by a terminator).
fn read_length(src: &[u8], pos: &mut usize, mut len: usize) -> Result<usize, Lz4Error> {
    loop {
        let b = *src.get(*pos).ok_or(Lz4Error::Truncated)?;
        *pos += 1;
        len = len.checked_add(b as usize).ok_or(Lz4Error::Truncated)?;
        if b != 255 {
            return Ok(len);
        }
    }
}

/// Decodes `src` into `dst`, stopping when `dst` is full or `src` ends at a
/// sequence boundary. Returns the number of bytes written.
pub fn decompress_partial(src: &[u8], dst: &mut [u8]) -> Result<usize, Lz4Error> {
    let mut ip = 0usize;
    let mut op = 0usize;

    while ip < src.len() && op < dst.len() {
        let token = src[ip];
        ip += 1;

        // Literals.
        let mut lit = (token >> 4) as usize;
        if lit == 15 {
            lit = read_length(src, &mut ip, lit)?;
        }
        let avail_in = src.len() - ip;
        if lit > avail_in {
            // The last sequence may be cut by the target size only.
            let n = avail_in.min(dst.len() - op);
            if op + n < dst.len() {
                return Err(Lz4Error::Truncated);
            }
            dst[op..op + n].copy_from_slice(&src[ip..ip + n]);
            return Ok(op + n);
        }
        let n = lit.min(dst.len() - op);
        dst[op..op + n].copy_from_slice(&src[ip..ip + n]);
        op += n;
        ip += lit;
        if op == dst.len() || ip == src.len() {
            // Output full, or this was the final literal-only sequence.
            return Ok(op);
        }

        // Match.
        if ip + 2 > src.len() {
            return Err(Lz4Error::Truncated);
        }
        let offset = u16::from_le_bytes([src[ip], src[ip + 1]]) as usize;
        ip += 2;
        if offset == 0 || offset > op {
            return Err(Lz4Error::BadOffset);
        }
        let mut mlen = (token & 15) as usize;
        if mlen == 15 {
            mlen = read_length(src, &mut ip, mlen)?;
        }
        mlen += 4;

        let n = mlen.min(dst.len() - op);
        let start = op - offset;
        if offset >= n {
            dst.copy_within(start..start + n, op);
        } else {
            // Overlapping copy repeats the last `offset` bytes. dst[start..op + copied]
            // is periodic with period `offset`, so each pass can copy everything written
            // so far, doubling the chunk size instead of copying byte by byte.
            let mut copied = 0;
            while copied < n {
                let k = (n - copied).min(op + copied - start);
                dst.copy_within(start..start + k, op + copied);
                copied += k;
            }
        }
        op += n;
    }
    Ok(op)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(len: usize) -> Vec<u8> {
        // Mix of runs, repeats and noise so all sequence kinds appear.
        let mut v = Vec::with_capacity(len);
        let mut x = 0x1234_5678u32;
        while v.len() < len {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            match x % 4 {
                0 => v.extend(std::iter::repeat_n((x >> 8) as u8, (x % 300) as usize)),
                1 => {
                    let n = v.len().min(64);
                    let tail: Vec<u8> = v[v.len() - n..].to_vec();
                    v.extend(tail);
                }
                _ => v.extend((0..(x % 50)).map(|i| (x >> (i % 24)) as u8)),
            }
        }
        v.truncate(len);
        v
    }

    #[test]
    fn matches_reference_encoder() {
        for len in [0usize, 1, 15, 16, 300, 2048, 4096, 65536, 200_000] {
            let data = sample(len);
            let compressed = lz4_flex::block::compress(&data);
            let mut out = vec![0u8; len];
            assert_eq!(
                decompress_partial(&compressed, &mut out).unwrap(),
                len,
                "len {len}"
            );
            assert_eq!(out, data, "len {len}");
        }
    }

    #[test]
    fn trailing_padding_is_ignored_once_full() {
        let data = sample(2048);
        let mut compressed = lz4_flex::block::compress(&data);
        compressed.extend_from_slice(&[0u8; 37]);
        let mut out = vec![0u8; 2048];
        assert_eq!(decompress_partial(&compressed, &mut out).unwrap(), 2048);
        assert_eq!(out, data);
    }

    #[test]
    fn partial_target_stops_early() {
        let data = sample(10_000);
        let compressed = lz4_flex::block::compress(&data);
        let mut out = vec![0u8; 1000];
        assert_eq!(decompress_partial(&compressed, &mut out).unwrap(), 1000);
        assert_eq!(out, data[..1000]);
    }

    #[test]
    fn overlapping_matches() {
        // "ab" then a match of offset 2, length 10 -> "abababababab".
        let src = [0x26, b'a', b'b', 0x02, 0x00];
        let mut out = [0u8; 12];
        // token: 2 literals, match len 6+4=10; no final literals needed for this test
        assert_eq!(decompress_partial(&src, &mut out).unwrap(), 12);
        assert_eq!(&out, b"abababababab");
    }

    #[test]
    fn rejects_corrupt_input() {
        let mut out = [0u8; 64];
        // Match before any output.
        assert_eq!(
            decompress_partial(&[0x00, 0x01, 0x00], &mut out),
            Err(Lz4Error::BadOffset)
        );
        // Offset zero.
        assert_eq!(
            decompress_partial(&[0x10, b'x', 0x00, 0x00], &mut out),
            Err(Lz4Error::BadOffset)
        );
        // Literal run longer than the input, output not full.
        assert_eq!(
            decompress_partial(&[0x50, b'x'], &mut out),
            Err(Lz4Error::Truncated)
        );
        // Match offset cut off.
        assert_eq!(
            decompress_partial(&[0x10, b'x', 0x01], &mut out),
            Err(Lz4Error::Truncated)
        );
        // Extended length cut off.
        assert_eq!(
            decompress_partial(&[0xF0, 255], &mut out),
            Err(Lz4Error::Truncated)
        );
        // Random noise never panics.
        let mut x = 99u32;
        for _ in 0..2000 {
            let src: Vec<u8> = (0..64)
                .map(|_| {
                    x = x.wrapping_mul(1_103_515_245).wrapping_add(12345);
                    (x >> 16) as u8
                })
                .collect();
            let _ = decompress_partial(&src, &mut out);
        }
    }
}
