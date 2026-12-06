//! Inputs made to cost memory or time: each is refused, or read in time that grows with its size.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use mncf::atmosphere;
use mncf::patches::{self, Patch, MAX_WRITTEN};

/// An IPS file of `records` runs of `count` bytes each.
fn ips_runs(records: usize, count: u16) -> Vec<u8> {
    let mut d = b"PATCH".to_vec();
    for k in 0..records {
        d.extend_from_slice(&((0x100 + k) as u32).to_be_bytes()[1..]);
        d.extend_from_slice(&[0, 0]);
        d.extend_from_slice(&count.to_be_bytes());
        d.push(0xAB);
    }
    d.extend_from_slice(b"EOF");
    d
}

#[test]
fn ips_runs_past_the_write_limit_are_refused_before_they_are_made() {
    // 2.4 KB asking for 19.6 MB; a file of 16 MiB of such runs would ask for about 130 GB
    let err = patches::read(&ips_runs(300, 0xFFFF)).unwrap_err();
    assert!(err.0.contains("write more than"), "{}", err.0);
    // up to the limit it reads: 256 runs of 65535 bytes are 16,776,960
    const _: () = assert!(256 * 0xFFFF <= MAX_WRITTEN && 257 * 0xFFFF > MAX_WRITTEN);
    assert_eq!(patches::read(&ips_runs(256, 0xFFFF)).unwrap().patches[0].records.len(), 256);
}

#[test]
fn pchtxt_writes_count_toward_the_same_limit() {
    let line = format!("{}\n", "00".repeat(1 << 16));
    let mut text = String::from("@enabled\n");
    for k in 0..257 {
        text.push_str(&format!("{:08X} {}", 0x100 + k, line));
    }
    let err = patches::read_pchtxt(&text).unwrap_err();
    assert!(err.0.contains("write more than"), "{}", err.0);
}

#[test]
fn offsets_past_64_bits_are_refused_not_wrapped() {
    for text in [
        "@flag offset_shift 0x8000000000000000\n",
        "@flag offset_shift -0x8000000000000001\n",
        "@flag offset_shift 0x7FFFFFFFFFFFFFFF\n@enabled\n00000001 00\n",
        // i128::MAX: adding the record's offset overflowed before
        "@flag offset_shift 170141183460469231731687303715884105727\n@enabled\n00000001 00\n",
    ] {
        assert!(patches::read_pchtxt(text).is_err(), "{:?}", text);
    }
    let ok = patches::read_pchtxt("@flag offset_shift -0x8000000000000000\n@enabled\n00000000 00\n").unwrap();
    assert_eq!(ok.patches[0].records[0].0, -(1i128 << 63));
}

#[test]
fn a_sign_after_the_base_is_no_number() {
    assert_eq!(patches::py_int0("0x-5"), None);
    assert_eq!(patches::py_int0("0x+5"), None);
    assert_eq!(patches::py_int0("-0x5"), Some(-5));
    assert_eq!(patches::py_int0("0x_5"), Some(5));
    assert!(patches::read_pchtxt("@flag offset_shift 0x-5\n").is_err());
}

#[test]
fn a_line_of_many_names_parses_in_linear_time() {
    // each name used to copy the rest of the line: 300,000 names, about 9e10 bytes copied
    let line = "[]".repeat(300_000) + "\n";
    let t = Instant::now();
    let entries = atmosphere::parse(&line, Some(&mut Vec::new())).unwrap();
    assert_eq!(entries.len(), 300_000);
    assert!(t.elapsed() < Duration::from_secs(5), "{:?}", t.elapsed());
}

/// What image_runs gave before: one map entry per byte, a later record winning.
fn reference(patch: &Patch, size: usize) -> Vec<(usize, Vec<u8>)> {
    let mut written = BTreeMap::new();
    for (offset, data) in &patch.records {
        for (k, &b) in data.iter().enumerate() {
            let at = offset - patches::NSO_HEADER + k as i128;
            if 0 <= at && at < size as i128 {
                written.insert(at as usize, b);
            }
        }
    }
    let mut runs: Vec<(usize, Vec<u8>)> = Vec::new();
    for (at, b) in written {
        match runs.last_mut() {
            Some((s, d)) if *s + d.len() == at => d.push(b),
            _ => runs.push((at, vec![b])),
        }
    }
    runs
}

#[test]
fn image_runs_give_what_the_byte_map_gave() {
    let mut x: u64 = 0x2545_F491_4F6C_DD1D;
    let mut next = |n: u64| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x % n
    };
    for _ in 0..500 {
        let records = (0..next(12) + 1)
            .map(|_| {
                let offset = next(0x180) as i128;
                let data = (0..next(40)).map(|_| next(256) as u8).collect();
                (offset, data)
            })
            .collect();
        let patch = Patch { name: String::new(), enabled: true, records };
        let size = next(0x100) as usize;
        assert_eq!(patches::image_runs(&patch, size).0, reference(&patch, size));
    }
}

#[test]
fn image_runs_of_many_overlapping_runs_stay_small() {
    let file = patches::read(&ips_runs(256, 0xFFFF)).unwrap();
    let t = Instant::now();
    let (runs, _) = patches::image_runs(&file.patches[0], 1 << 20);
    // one span from 0 to 255 + 65535, not a map of 16 million entries
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].1.len(), 255 + 0xFFFF);
    assert!(t.elapsed() < Duration::from_secs(5), "{:?}", t.elapsed());
}
