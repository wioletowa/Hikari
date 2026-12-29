//! Заливки во весь экран: мягкое поле цвета с зерном и размытие куска холста. Живут здесь, потому что
//! этот крейт и в отладочной сборке собирается с оптимизацией, а миллион точек без неё — десятки мс.

use crate::gfx::R;

/// Положить сетку на весь холст с плотностью k и зерном размаха noise. Цвет меняется плавно, поэтому
/// считается один на два ряда, а зерно — у каждой точки своё. Целые числа и ровные ряды по
/// каналам: такое процессор складывает помногу за раз
pub fn lay(buf: &mut [u32], (w, h): (usize, usize), (px, gw, gh): (&[[f32; 3]], usize, usize), k: f32, tile: &[f32; 65536], noise: f32) {
    /// дробных разрядов у цвета
    const UP: i32 = 6;
    let size = noise * (1 << UP) as f32;
    let tile: Vec<i16> = tile.iter().map(|v| (v * size) as i16 + (1 << (UP - 1))).collect();
    let tile = &tile;
    let k = (k.clamp(0.0, 1.0) * 256.0) as i32;
    let part = (h / 2).next_multiple_of(2).max(2);
    std::thread::scope(|scope| {
        for (n, rows) in buf.chunks_mut(part * w).enumerate() {
            scope.spawn(move || {
                let mut line = vec![[0.0f32; 3]; gw];
                let mut c = [vec![0i16; w], vec![0i16; w], vec![0i16; w]];
                let mut dust = vec![0i16; w];
                let step = (gw - 1) as f32 / (w - 1).max(1) as f32;
                // первая точка клетки j
                let edge = |j: usize| if j + 1 >= gw { w } else { ((j as f32 / step).ceil() as usize).min(w) };
                for (i, row) in rows.chunks_mut(w).enumerate() {
                    let y = n * part + i;
                    if i % 2 == 0 {
                        let fy = y as f32 * (gh - 1) as f32 / (h - 1).max(1) as f32;
                        let j = (fy as usize).min(gh - 2);
                        let (a, b) = (&px[j * gw..(j + 1) * gw], &px[(j + 1) * gw..(j + 2) * gw]);
                        for ((o, a), b) in line.iter_mut().zip(a).zip(b) {
                            *o = std::array::from_fn(|i| a[i] + (b[i] - a[i]) * (fy - j as f32));
                        }
                        // от узла до узла цвет идёт по прямой: начало и шаг, без поиска клетки на точку
                        for j in 0..gw - 1 {
                            let (from, to) = (edge(j), edge(j + 1));
                            for (n, c) in c.iter_mut().enumerate() {
                                let slope = (line[j + 1][n] - line[j][n]) * step;
                                let start = line[j][n] + (from as f32 - j as f32 / step) * slope;
                                let fine = (1 << (UP + 8)) as f32;
                                let (start, slope) = ((start * fine) as i32, (slope * fine) as i32);
                                for (x, o) in c[from..to].iter_mut().enumerate() {
                                    *o = (start.wrapping_add(slope.wrapping_mul(x as i32)) >> 8) as i16;
                                }
                            }
                        }
                    }
                    let own = &tile[(y & 255) << 8..((y & 255) + 1) << 8];
                    dust.chunks_mut(256).for_each(|part| part.copy_from_slice(&own[..part.len()]));
                    // сложение без проверок на переполнение: с ними ряд считается по одной точке
                    let out = |v: i16, d: i16| (v.saturating_add(d).clamp(0, (256 << UP) - 1) >> UP) as i32;
                    let [red, green, blue] = &c;
                    let all = row.iter_mut().zip(red).zip(green).zip(blue).zip(&dust);
                    if k >= 256 {
                        for ((((p, r), g), b), d) in all {
                            *p = 0xff000000 | (out(*r, *d) << 16 | out(*g, *d) << 8 | out(*b, *d)) as u32;
                        }
                    } else {
                        for ((((p, r), g), b), d) in all {
                            let was = *p as i32;
                            let blend = |a: i32, b: i32| a.wrapping_add(b.wrapping_sub(a).wrapping_mul(k) >> 8);
                            let v = [blend(was >> 16 & 255, out(*r, *d)), blend(was >> 8 & 255, out(*g, *d)), blend(was & 255, out(*b, *d))];
                            *p = 0xff000000 | (v[0] << 16 | v[1] << 8 | v[2]) as u32;
                        }
                    }
                }
            });
        }
    });
}

/// размытый кусок холста: три прохода средним по строкам и столбцам, край повторяется
pub fn blurred(buf: &[u32], w: i32, r: R, rad: i32) -> Vec<u32> {
    if r.empty() {
        return vec![];
    }
    let (rw, rh) = (r.w as usize, r.h as usize);
    let mut a: Vec<u32> = (0..rh).flat_map(|y| {
        let at = (r.y as usize + y) * w as usize + r.x as usize;
        buf[at..at + rw].to_vec()
    }).collect();
    let pass = |src: &[u32], w: usize, h: usize| -> Vec<u32> {
        let mut out = vec![0; src.len()];
        for y in 0..h {
            let row = &src[y * w..(y + 1) * w];
            let get = |i: i32| row[i.clamp(0, w as i32 - 1) as usize];
            let mut sum = [0i32; 3];
            let add = |p: u32, k: i32, sum: &mut [i32; 3]| {
                for (s, b) in sum.iter_mut().zip([16, 8, 0]) {
                    *s += k * (p >> b & 255) as i32;
                }
            };
            (-rad..=rad).for_each(|i| add(get(i), 1, &mut sum));
            for x in 0..w {
                // на выходе картинка повёрнута: второй проход идёт по столбцам
                let n = 2 * rad + 1;
                out[x * h + y] = 0xff000000 | ((sum[0] / n) << 16 | (sum[1] / n) << 8 | sum[2] / n) as u32;
                add(get(x as i32 + rad + 1), 1, &mut sum);
                add(get(x as i32 - rad), -1, &mut sum);
            }
        }
        out
    };
    for _ in 0..3 {
        a = pass(&pass(&a, rw, rh), rh, rw);
    }
    a
}
