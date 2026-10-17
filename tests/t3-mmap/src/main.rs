//! T3 (mmap part): how fast can the Kindle read /dev/fb0 through mmap, compared
//! with read() and with plain RAM? Read-only: the framebuffer is mapped
//! PROT_READ and only copied out of. Geometry comes from sysfs.

use std::fs::{self, File};
use std::hint::black_box;
use std::os::fd::AsRawFd;
use std::os::unix::fs::FileExt;
use std::time::Instant;

fn sysfs(name: &str) -> String {
    let path = format!("/sys/class/graphics/fb0/{name}");
    fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}")).trim().to_string()
}

/// Times `ops` calls of `f` (after one warm-up call) and prints throughput.
fn bench(label: &str, bytes_per_op: usize, ops: usize, mut f: impl FnMut()) {
    f();
    let start = Instant::now();
    for _ in 0..ops {
        f();
    }
    let secs = start.elapsed().as_secs_f64();
    let mb = (bytes_per_op * ops) as f64 / 1_048_576.0;
    println!(
        "{label:<42} {secs:7.3}s {:8.1} MB/s {:9.3} ms/op",
        mb / secs,
        1000.0 * secs / ops as f64
    );
}

/// Touches every byte (8 at a time), like a hash pass would.
fn sum_u64(data: &[u8]) -> u64 {
    data.chunks_exact(8)
        .map(|c| u64::from_le_bytes(c.try_into().unwrap()))
        .fold(0, u64::wrapping_add)
}

fn main() {
    let stride: usize = sysfs("stride").parse().unwrap();
    let virt_rows: usize = sysfs("virtual_size").split(',').nth(1).unwrap().parse().unwrap();
    // modes looks like "U:1860x2480p-0"
    let mode = sysfs("modes");
    let (w, h) = mode
        .split(':')
        .nth(1)
        .and_then(|m| m.split('p').next())
        .and_then(|m| m.split_once('x'))
        .map(|(w, h)| (w.parse::<usize>().unwrap(), h.parse::<usize>().unwrap()))
        .expect("modes");
    let frame = stride * h;
    let map_len = stride * virt_rows;
    println!("fb0: {w}x{h} visible, stride {stride}, {virt_rows} virtual rows, frame {frame} B");

    let file = File::open("/dev/fb0").expect("open /dev/fb0");
    // SAFETY: read-only shared mapping of the framebuffer; we only read it.
    let ptr = unsafe {
        libc::mmap(
            std::ptr::null_mut(),
            map_len,
            libc::PROT_READ,
            libc::MAP_SHARED,
            file.as_raw_fd(),
            0,
        )
    };
    assert_ne!(ptr, libc::MAP_FAILED, "mmap: {}", std::io::Error::last_os_error());
    // SAFETY: the mapping is map_len bytes and lives until the process exits.
    let fb: &[u8] = unsafe { std::slice::from_raw_parts(ptr as *const u8, map_len) };

    let mut buf = vec![0u8; frame];
    let ram = vec![1u8; frame];

    println!("\n== full frame");
    bench("RAM -> RAM copy (baseline)", frame, 50, || buf.copy_from_slice(&ram));
    bench("RAM scan, sum u64 (baseline)", frame, 50, || {
        black_box(sum_u64(black_box(&ram)));
    });
    bench("read() into RAM", frame, 20, || file.read_exact_at(&mut buf, 0).unwrap());
    bench("mmap copy into RAM", frame, 20, || buf.copy_from_slice(&fb[..frame]));
    bench("mmap scan in place, sum u64", frame, 20, || {
        black_box(sum_u64(black_box(&fb[..frame])));
    });

    // Pen-sized windows somewhere in the middle of the page.
    for (ww, wh) in [(256, 256), (128, 128), (64, 64)] {
        let (wx, wy) = (800, 1200);
        let mut win = vec![0u8; ww * wh];
        println!("\n== {ww}x{wh} window ({} B)", ww * wh);
        bench("mmap copy, row by row", ww * wh, 2000, || {
            for r in 0..wh {
                let o = (wy + r) * stride + wx;
                win[r * ww..(r + 1) * ww].copy_from_slice(&fb[o..o + ww]);
            }
        });
        bench("pread, one call per row", ww * wh, 2000, || {
            for r in 0..wh {
                let o = ((wy + r) * stride + wx) as u64;
                file.read_exact_at(&mut win[r * ww..(r + 1) * ww], o).unwrap();
            }
        });
    }
}
