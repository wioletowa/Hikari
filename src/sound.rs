// Звуки шелла без файлов в комплекте: сигнал таймера синтезируется здесь же — три мягких удара, как
// по деревянным брускам, и последний звенит дольше. WAV пишется один раз в кеш, играет pw-play (или
// paplay, aplay).

use std::path::PathBuf;

const RATE: u32 = 44_100;

/// удары: когда (с), частота, за сколько стихает (с), громкость
const HITS: &[(f32, f32, f32, f32)] = &[
    (0.0, 659.3, 0.16, 0.75),
    (0.15, 830.6, 0.16, 0.8),
    (0.30, 1318.5, 0.34, 1.0),
];
const LONG: f32 = 1.6;

/// отсчёты сигнала (16 бит, моно)
pub fn chime_pcm() -> Vec<i16> {
    let tone = |t: f32, f: f32, fade: f32| {
        let wave = |k: f32| (t * f * k * std::f32::consts::TAU).sin();
        // сам тон, тихая октава и короткий призвук удара
        let body = (wave(1.0) + 0.18 * wave(2.0)) * (-t / fade).exp();
        let knock = 0.22 * wave(3.93) * (-t / 0.03).exp();
        (body + knock) * (t / 0.004).min(1.0)
    };
    (0..(RATE as f32 * LONG) as usize)
        .map(|i| {
            let t = i as f32 / RATE as f32;
            let sum: f32 = HITS.iter().filter(|h| t >= h.0).map(|h| h.3 * tone(t - h.0, h.1, h.2)).sum();
            // к самому концу — ровно в тишину
            (sum * ((LONG - t) / 0.2).min(1.0) * 0.4 * i16::MAX as f32) as i16
        })
        .collect()
}

/// WAV: заголовок RIFF и отсчёты
pub fn wav(pcm: &[i16]) -> Vec<u8> {
    let data = (pcm.len() * 2) as u32;
    let mut b = Vec::with_capacity(44 + data as usize);
    b.extend(b"RIFF");
    b.extend((36 + data).to_le_bytes());
    b.extend(b"WAVEfmt ");
    b.extend(16u32.to_le_bytes());
    b.extend(1u16.to_le_bytes());
    b.extend(1u16.to_le_bytes());
    b.extend(RATE.to_le_bytes());
    b.extend((RATE * 2).to_le_bytes());
    b.extend(2u16.to_le_bytes());
    b.extend(16u16.to_le_bytes());
    b.extend(b"data");
    b.extend(data.to_le_bytes());
    for s in pcm {
        b.extend(s.to_le_bytes());
    }
    b
}

fn chime_file() -> Option<PathBuf> {
    let dir = hikari_px::paths::cache_dir().join("hikari");
    let p = dir.join("timer-bell.wav");
    if !p.exists() {
        std::fs::create_dir_all(&dir).ok()?;
        // прежний сигнал
        let _ = std::fs::remove_file(dir.join("timer-chime.wav"));
        std::fs::write(&p, wav(&chime_pcm())).ok()?;
    }
    Some(p)
}

/// сыграть сигнал таймера с громкостью 0..1 (в своей нити: плеер ждать не нужно)
pub fn chime(volume: f32) {
    let v = volume.clamp(0.0, 1.0);
    if v <= 0.0 {
        return;
    }
    std::thread::spawn(move || {
        let Some(p) = chime_file() else { return };
        let players: [(&str, Vec<String>); 3] = [
            ("pw-play", vec![format!("--volume={v:.2}")]),
            ("paplay", vec![format!("--volume={}", (v * 65536.0) as u32)]),
            ("aplay", vec![]),
        ];
        for (player, args) in players {
            let ok = std::process::Command::new(player)
                .args(&args)
                .arg(&p)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .is_ok_and(|s| s.success());
            if ok {
                return;
            }
        }
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn chime_is_short_and_wav_is_well_formed() {
        let pcm = super::chime_pcm();
        let secs = pcm.len() as f32 / super::RATE as f32;
        assert!(secs > 0.5 && secs < 2.0, "{secs}");
        let w = super::wav(&pcm);
        assert_eq!(&w[..4], b"RIFF");
        assert_eq!(&w[8..16], b"WAVEfmt ");
        assert_eq!(w.len(), 44 + pcm.len() * 2);
        // не хрипит и к концу затухает
        assert!(pcm.iter().all(|v| v.abs() < 32_000));
        assert!(pcm.last().unwrap().abs() < 200);
    }
}
