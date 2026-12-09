// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 devgalib and Skiff contributors

//! The app icon, drawn procedurally (rounded gradient tile with up/down arrows),
//! so the binary needs no image files. `packaging/linux/io.github.devgalib.Skiff.svg`
//! is the same design as a vector.

const C1: [f32; 3] = [108.0, 140.0, 255.0];
const C2: [f32; 3] = [61.0, 214.0, 198.0];

/// Arrow strokes in unit coordinates: an up arrow (send) and a down arrow (receive).
const SEGMENTS: [((f32, f32), (f32, f32)); 6] = [
    ((0.375, 0.72), (0.375, 0.28)),
    ((0.375, 0.28), (0.27, 0.385)),
    ((0.375, 0.28), (0.48, 0.385)),
    ((0.625, 0.28), (0.625, 0.72)),
    ((0.625, 0.72), (0.52, 0.615)),
    ((0.625, 0.72), (0.73, 0.615)),
];

/// RGBA pixels of a `size`×`size` icon.
pub fn render(size: u32) -> Vec<u8> {
    let s = size as f32;
    let aa = 1.0 / s;
    let stroke = 0.047;
    let mut px = vec![0u8; (size * size * 4) as usize];
    for y in 0..size {
        for x in 0..size {
            let u = (x as f32 + 0.5) / s;
            let v = (y as f32 + 0.5) / s;
            let d_tile = rounded_box(u - 0.5, v - 0.5, 0.46, 0.21);
            let a_tile = (0.5 - d_tile / aa).clamp(0.0, 1.0);
            if a_tile <= 0.0 {
                continue;
            }
            let t = ((u * 0.55 + v * 0.45) * 1.05 - 0.02).clamp(0.0, 1.0);
            let mut col = lerp(C1, C2, t);
            // Soft top highlight.
            let hl = (1.0 - v * 2.2).clamp(0.0, 1.0) * 0.10;
            col = lerp(col, [255.0; 3], hl);
            let d_arrow = SEGMENTS.iter().map(|&(a, b)| segment(u, v, a, b)).fold(f32::MAX, f32::min) - stroke;
            let a_arrow = (0.5 - d_arrow / aa).clamp(0.0, 1.0);
            col = lerp(col, [255.0; 3], a_arrow);
            let i = ((y * size + x) * 4) as usize;
            px[i] = col[0] as u8;
            px[i + 1] = col[1] as u8;
            px[i + 2] = col[2] as u8;
            px[i + 3] = (a_tile * 255.0) as u8;
        }
    }
    px
}

fn lerp(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

fn rounded_box(px: f32, py: f32, half: f32, r: f32) -> f32 {
    let qx = px.abs() - half + r;
    let qy = py.abs() - half + r;
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r
}

fn segment(px: f32, py: f32, a: (f32, f32), b: (f32, f32)) -> f32 {
    let (pax, pay) = (px - a.0, py - a.1);
    let (bax, bay) = (b.0 - a.0, b.1 - a.1);
    let h = ((pax * bax + pay * bay) / (bax * bax + bay * bay)).clamp(0.0, 1.0);
    (pax - bax * h).hypot(pay - bay * h)
}
