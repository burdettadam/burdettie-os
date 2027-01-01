// SPDX-License-Identifier: MIT OR Apache-2.0
//! Native, allocation-free metadata benchmark; does not execute guest code.
use burdettie_macho_core::{
    mapping::{protection_runs, Extent, Run},
    Image, Universal,
};
use std::{hint::black_box, time::Instant};

fn fat(count: u32) -> Vec<u8> {
    let mut data = Vec::new();
    for word in [0xcafebabeu32, count] {
        data.extend(word.to_be_bytes());
    }
    for i in 0..count {
        for word in [0x01000007u32, 3, 4096 * (i + 1), 4096, 12] {
            data.extend(word.to_be_bytes());
        }
    }
    data
}

fn thin(count: u32) -> Vec<u8> {
    let mut data = Vec::new();
    for word in [0xfeedfacfu32, 0x01000007, 3, 2, count, 72 * count, 0, 0] {
        data.extend(word.to_le_bytes());
    }
    for i in 0..count {
        data.extend(0x19u32.to_le_bytes()); // LC_SEGMENT_64
        data.extend(72u32.to_le_bytes());
        data.extend(*b"__TEXT\0\0\0\0\0\0\0\0\0\0");
        for word in [
            0x100000000 + 4096 * u64::from(i),
            4096,
            4096 * u64::from(i),
            4096,
        ] {
            data.extend(word.to_le_bytes());
        }
        for word in [5u32, 5, 0, 0] {
            data.extend(word.to_le_bytes());
        }
    }
    data
}

fn measure<T>(name: &str, loops: u32, samples: u32, mut f: impl FnMut() -> T) {
    for _ in 0..100 {
        black_box(f());
    }
    for sample in 0..samples {
        let start = Instant::now();
        for _ in 0..loops {
            black_box(f());
        }
        let ns = start.elapsed().as_secs_f64() * 1e9 / f64::from(loops);
        println!("{name},{sample},{loops},{ns:.3}");
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let loops: u32 = args
        .next()
        .map(|x| x.parse().expect("iterations"))
        .unwrap_or(20_000);
    let samples: u32 = args
        .next()
        .map(|x| x.parse().expect("samples"))
        .unwrap_or(12);
    assert!(
        loops > 0 && samples >= 2 && args.next().is_none(),
        "usage: reader_profile [iterations>0] [samples>=2]"
    );
    println!("workload,sample,iterations,ns_per_op");
    for count in [2u32, 16, 64] {
        let bytes = fat(count);
        let file_size = 4096 * u64::from(count + 1);
        let operation = || {
            Universal::parse(black_box(&bytes), black_box(file_size), 64)
                .unwrap()
                .candidates()
                .map(|row| row.unwrap().offset)
                .sum::<u64>()
        };
        assert_eq!(
            operation(),
            4096 * u64::from(count) * u64::from(count + 1) / 2
        );
        measure(&format!("fat_{count}"), loops, samples, operation);
    }
    for count in [1u32, 8, 32, 64] {
        let bytes = thin(count);
        let file_size = 4096 * u64::from(count);
        let operation = || {
            Image::parse(black_box(&bytes))
                .unwrap()
                .loader_span(black_box(file_size), 4096, 64)
                .unwrap()
        };
        assert_eq!(operation(), 0x100000000..0x100000000 + file_size);
        measure(&format!("inspect_{count}"), loops, samples, operation);
    }
    for page in [4096u64, 16384, 65536] {
        let extent = Extent {
            address: 4096,
            size: 65536,
            offset: 0,
            file_size: 4096,
        };
        let operation = || {
            black_box(extent)
                .layout(65536, 0, black_box(page), 1)
                .unwrap()
        };
        assert_eq!(operation().copy, page != 4096);
        measure(&format!("layout_{page}"), loops, samples, operation);
    }
    for count in [2usize, 16, 64] {
        let ranges: Vec<_> = (0..count)
            .map(|i| Run {
                start: 8192 * i as u64,
                end: 8192 * i as u64 + 12288,
                bits: 1 << (i % 2),
            })
            .collect();
        let operation =
            || protection_runs(black_box(&ranges)).fold(0u64, |s, r| s + (r.end - r.start));
        assert_eq!(operation(), 8192 * count as u64 + 4096);
        measure(&format!("protection_{count}"), loops, samples, operation);
    }
}
