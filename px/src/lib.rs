// hikari-px: всё, из чего состоит вид шелла — холст, шрифты, тема из одного акцента, иконки, немедленный UI. Общая для шелла и
// приложений (файлы, диалог выбора файлов), чтобы они выглядели как одно целое.

mod color;
pub mod face;
pub mod field;
pub mod font;
pub mod glyphs;
pub mod gfx;
pub mod i18n;
pub mod icons;
pub mod istyle;
pub mod log;
pub mod paths;
pub mod theme;
pub mod time;
pub mod ui;

/// время «1:05» или «1:02:03» (плееры шелла)
pub fn clock(secs: f64) -> String {
    let s = secs.max(0.0) as u64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

/// FNV-1a: короткий устойчивый хэш для имён в кеше и отпечатков (не криптография); начало — FNV0,
/// продолжение — прошлый h
pub const FNV0: u64 = 0xcbf2_9ce4_8422_2325;
pub fn fnv(mut h: u64, d: &[u8]) -> u64 {
    for b in d {
        h = (h ^ *b as u64).wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// вернуть системе свободную память кучи после большого декода. Только glibc: musl (Alpine) такого
/// вызова не знает и свободные страницы отдаёт сам
pub fn trim_heap() {
    #[cfg(target_env = "gnu")]
    unsafe {
        libc::malloc_trim(0);
    }
}

/// Код, который процесс не исполняет, — из памяти. При старте ядро читает бинарь с запасом
/// (упреждающее чтение и соседние страницы на каждый промах): у портала файлов так в памяти 5 МБ
/// кода из 6.6, хотя работает малая часть. Когда старт позади: страницы своего бинаря (только
/// чтение и исполнение, не данные) — назад ядру (MADV_PAGEOUT), упреждающее чтение для них выкл.
/// (MADV_RANDOM): дальше в памяти то, что исполняется, холодное читается при первом вызове.
/// Страницы, которые держит и другой процесс, ядро не трогает. Ядро старше 5.4 — ничего не меняется
pub fn shed_code() {
    own_maps(|_, a, len| unsafe {
        libc::madvise(a, len, libc::MADV_RANDOM);
        libc::madvise(a, len, libc::MADV_PAGEOUT);
    });
}

/// То же, но мягко и потому часто: страницы кода уходят только из процесса, а в кеше системы
/// остаются. Нужное возвращается без чтения с диска, поэтому горячему коду (бар, тик) это не мешает.
/// Только код и неизменные данные из начала файла: в остальных отображениях бывают страницы,
/// изменённые загрузчиком, — их MADV_DONTNEED стёр бы
pub fn unmap_code() {
    own_maps(|clean, a, len| {
        if clean {
            unsafe { libc::madvise(a, len, libc::MADV_DONTNEED) };
        }
    });
}

/// отображения своего бинаря, доступные только для чтения и исполнения: точно ли их не правил
/// загрузчик, начало, длина
fn own_maps(mut each: impl FnMut(bool, *mut libc::c_void, usize)) {
    use std::os::unix::fs::MetadataExt;
    // по inode и пути: устройство в maps у btrfs другое, чем в stat (номер подтома)
    let Ok(me) = std::fs::metadata("/proc/self/exe") else {
        return;
    };
    let ino = me.ino().to_string();
    let exe = paths::self_exe().to_string_lossy().to_string();
    let gone = format!("{exe} (deleted)");
    let Ok(maps) = std::fs::read_to_string("/proc/self/maps") else {
        return;
    };
    for l in maps.lines() {
        // адреса права смещение устройство inode путь
        let f: Vec<&str> = l.split_whitespace().take(5).collect();
        if f.len() < 5
            || f[4] != ino
            || !(l.ends_with(&exe) || l.ends_with(&gone))
            || f[1].as_bytes().get(1) != Some(&b'-')
        {
            continue;
        }
        let Some((a, b)) = f[0].split_once('-') else {
            continue;
        };
        let (Ok(a), Ok(b)) = (usize::from_str_radix(a, 16), usize::from_str_radix(b, 16)) else {
            continue;
        };
        if b > a {
            let clean = f[1] == "r-xp" || f[2].bytes().all(|c| c == b'0');
            each(clean, a as *mut libc::c_void, b - a);
        }
    }
}

#[cfg(test)]
mod tests {
    /// код и шрифты убраны из процесса, а всё работает дальше: страницы возвращаются сами
    #[test]
    fn unmapped_pages_come_back() {
        let mut f = crate::font::Fonts::new();
        assert!(f.glyph(crate::font::PX, 'Ж').is_some());
        super::unmap_code();
        crate::font::unmap();
        assert!(f.glyph(crate::font::PX, '界').is_some());
        assert_eq!(super::clock(65.0), "1:05");
    }
}
