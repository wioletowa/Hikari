// Панель виджета: текущее оформление и размещение, подробности только по выбору.
use crate::app::State;
use crate::config::Widget;
use crate::font::PX;
use crate::gfx::{BoxStyle, R};
use crate::ui::{Act, Cur, Tone, Ui};
use crate::widgets::{
    color, kind_icon, name_of, widget_color, ANIMS, CLOCK_STYLES, COLORS, KINDS,
    plate_preset, plate_shadow, plate_shape, plate_tone, PLATES, PLATE_SHADOWS, PLATE_SHAPES, PLATE_TONES, SOURCES, STYLES,
};

const PAD: i32 = 18;
/// ширина содержимого
const LW: i32 = 394;
/// ширина управления справа от подписи
const CW: i32 = 244;
const ROW: i32 = 40;

/// циферблаты по видам: цифровые и стрелочные (круглые)
pub const DIGITAL: &[&str] = &[
    "digits", "stack", "matrix", "monoblock", "standby", "expressive", "day", "tonal",
];
pub const ANALOG: &[&str] = &["analog", "arc", "wave"];
const CLOCK_TYPES: &[(&str, &str)] = &[("digital", "цифровые"), ("analog", "стрелочные")];
const LAYERS: &[(&str, &str)] = &[("clock", "над обоями"), ("wallclock", "за объектом")];

pub fn is_analog(style: &str) -> bool {
    ANALOG.contains(&style)
}

/// строки раскладки: одна и та же для размера и для рисования
enum Row {
    Head,
    Tabs(bool),
    StyleLink,
    InkLink(&'static str, &'static str),
    PlateLink,
    /// готовые подложки с образцами
    Plates,
    /// раскрыть углы, заливку и тень
    PlateMore,
    ChoiceLink(&'static str,&'static str),
    Opt(&'static str,&'static str,&'static str),
    Face(&'static str),
    FontLink,
    FontSearch,
    FontOption(usize),
    FontEmpty,
    PhotoAuto(bool),
    Pager(usize, usize),
    Sec(&'static str),
    /// подпись и сегменты; ключ настройки и варианты
    Seg(
        &'static str,
        &'static str,
        &'static [(&'static str, &'static str)],
    ),
    /// подпись и переключатель
    Switch(&'static str, &'static str, bool),
    Colors,
    TileColor(&'static str, &'static str, usize, &'static str),
    ExpressiveColor(&'static str, &'static str, usize),
    /// плитки циферблатов выбранного вида
    Faces,
    Size,
    /// громкость сигнала таймера и «прослушать»
    Volume,
    Foot,
}

fn is_clock(w: &Widget) -> bool {
    matches!(w.kind.as_str(), "clock" | "wallclock")
}

fn plate_rows(v: &mut Vec<Row>, w: &Widget, contrast_def: bool) {
    v.push(Row::Sec("подложка"));
    v.push(Row::Switch("подложка", "frame", w.frame));
    if w.frame {
        v.push(Row::Plates);
        v.push(Row::PlateMore);
        v.push(Row::Seg("углы", "plate_shape", PLATE_SHAPES));
        v.push(Row::Seg("заливка", "plate_tone", PLATE_TONES));
        v.push(Row::Seg("тень", "plate_shadow", PLATE_SHADOWS));
    } else {
        v.push(Row::Switch(
            "авто-контраст",
            "contrast",
            w.contrast.unwrap_or(contrast_def),
        ));
    }
}

fn rows(w: &Widget, contrast_def: bool) -> Vec<Row> {
    let mut v = vec![Row::Head, Row::Sec("виджет")];
    match w.kind.as_str() {
        "photo" => {
            v.push(Row::PhotoAuto(w.photo.interval_mode() == "custom"));
            v.push(Row::Seg("окраска", "photo_tone", crate::wall::TONES));
            v.push(Row::Seg("пикселизация", "photo_pixel", crate::widget_photo::PIXELS));
            v.extend([Row::Colors, Row::Size, Row::Foot]);
            return v;
        }
        "tileclock" => {
            v.push(Row::Seg("раскладка плиток", "tile_direction", crate::widgets::TILE_DIRECTIONS));
            v.push(Row::Switch("секунды", "tile_seconds", w.tile_clock.show_seconds));
            v.push(Row::TileColor("цвет часов", "tile_hour_color", 0, "#202022"));
            v.push(Row::TileColor("цвет минут", "tile_minute_color", 1, "#e3161b"));
            if w.tile_clock.show_seconds {
                v.push(Row::TileColor("цвет секунд", "tile_second_color", 2, "#d9d8d1"));
            }
            v.push(Row::Size);
            v.push(Row::Foot);
            return v;
        }
        "btbattery" => {
            v.push(Row::Switch("всегда четыре слота", "bt_fixed_slots", w.bt_fixed_slots));
            v.push(Row::Size);
            plate_rows(&mut v, w, contrast_def);
            v.push(Row::Foot);
            return v;
        }
        "clock" | "wallclock" => {
            v.push(Row::Seg("вид", "clock_type", CLOCK_TYPES));
            v.push(Row::Faces);
            let style = crate::widgets::clock_style_of(w);
            if crate::widgets::clock_face_shows_seconds(w) {
                v.push(Row::Switch(
                    if style == "arc" { "секунды по дуге" } else { "секунды" },
                    "seconds", w.seconds,
                ));
            }
            v.push(Row::Switch("дата", "date", w.clock_date()));
            if style == "matrix" {
                v.push(Row::Seg("цвет точек", "terminal_ink", crate::widgets::TERMINAL_INKS));
            }
            if style == "expressive" {
                v.push(Row::ExpressiveColor("цвет часов", "expressive_hours", 0));
                v.push(Row::ExpressiveColor("цвет минут", "expressive_minutes", 1));
            }
            if w.kind == "wallclock" && crate::widgets::clock_style_of(w) == "digits" {
                v.push(Row::Switch("погода", "weather", w.weather));
            }
        }
        "graph" => {
            v.push(Row::Seg("данные", "source", SOURCES));
            v.push(Row::Seg("график", "style", STYLES));
            v.push(Row::Seg("анимация", "anim", ANIMS));
        }
        "net" => {
            v.push(Row::Seg("график", "style", STYLES));
            v.push(Row::Seg("анимация", "anim", ANIMS));
        }
        "media" => {
            v.push(Row::Seg("стиль", "look", crate::widgets::MEDIA_LOOKS));
            match crate::widgets::media_look(w) {
                "eq" => v.push(Row::Seg("эквалайзер", "style", STYLES)),
                "card" => {
                    v.push(Row::Seg("слева", "disc", crate::widgets::DISCS));
                    v.push(Row::Switch("пиксельная обложка", "pixel_art", w.pixel_art));
                    v.push(Row::Seg("прогресс", "progress", crate::widgets::PROGRESS));
                }
                _ => {}
            }
        }
        "timer" => v.push(Row::Volume),
        _ => {}
    }
    if matches!(w.kind.as_str(), "graph" | "net" | "media") && !crate::widgets::styled_media(w) {
        v.push(Row::Switch("подпись", "label", w.label));
    }
    v.push(Row::Size);
    if crate::widgets::styled_media(w) {
        v.push(Row::Colors);
        v.push(Row::Foot);
        return v;
    }
    if !is_clock(w) || !matches!(crate::widgets::clock_style_of(w), "matrix" | "expressive") {
        v.push(Row::Colors);
    }
    if is_clock(w) {
        v.push(Row::Seg("слой", "layer", LAYERS));
        if w.kind == "wallclock" {
            v.push(Row::Switch("место само", "auto", w.auto));
            v.push(Row::Switch(
                "авто-контраст",
                "contrast",
                w.contrast.unwrap_or(contrast_def),
            ));
        }
    }
    if w.kind != "wallclock" {
        plate_rows(&mut v, w, contrast_def);
    }
    v.push(Row::Foot);
    v
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Look, Place, Faces(bool), Ink(&'static str), Cover, Choice(&'static str), Font,
}

#[derive(Clone, Copy, Debug)]
pub struct Nav {
    pub page: Page,
    pub part: usize,
    pub plate_open:bool,
    /// Доступная высота с учётом логических координат выбранного выхода и бара.
    pub height: i32,
}
impl Default for Nav {
    fn default() -> Self { Self { page: Page::Look, part: 0, plate_open:false, height: 704 } }
}
impl Nav {
    pub fn detail(self) -> bool { !matches!(self.page, Page::Look | Page::Place) }
    pub fn go(&mut self, w: &Widget, cmd: &'static str) {
        match cmd {
            "next" => { self.part = self.part.saturating_add(1); return; },
            "prev" => { self.part = self.part.saturating_sub(1); return; },
            "place" => self.page = Page::Place,
            "font" if crate::widget_fonts::supports(w) => self.page = Page::Font,
            "faces" => self.page = Page::Faces(is_analog(crate::widgets::clock_style_of(w))),
            "digital" | "analog" => self.page = Page::Faces(cmd == "analog"),
            "plate" => { self.plate_open=!self.plate_open; self.part=0; return; }
            "disc" => self.page=Page::Cover,
            "look_media" | "progress" | "plate_shape" | "plate_tone" | "plate_shadow" => self.page=Page::Choice(cmd),
            "color" | "tile_hour_color" | "tile_minute_color" | "tile_second_color"
                | "expressive_hours" | "expressive_minutes" => self.page = Page::Ink(cmd),
            _ => self.page = Page::Look,
        }
        self.part = 0;
    }
}

fn category(r: &Row) -> Page {
    match r {
        Row::Size | Row::Seg(_, "layer", _) | Row::Switch(_, "auto" | "contrast", _) => Page::Place,

        _ => Page::Look,
    }
}

fn ink_key(r: &Row) -> Option<(&'static str, &'static str)> {
    match r {
        Row::Colors => Some(("цвет", "color")),
        Row::TileColor(label, key, ..) | Row::ExpressiveColor(label,key,..) => Some((label,key)),
        _ => None,
    }
}

fn choices(key:&str)->(&'static str,&'static str,&'static [(&'static str,&'static str)]) {
    match key {
        "look_media"=>("стиль плеера","look",crate::widgets::MEDIA_LOOKS),
        "progress"=>("полоса прогресса","progress",crate::widgets::PROGRESS),
        "plate_shape"=>("углы","plate_shape",PLATE_SHAPES),
        "plate_tone"=>("заливка","plate_tone",PLATE_TONES),
        "plate_shadow"=>("тень","plate_shadow",PLATE_SHADOWS),
        _=>("слева","disc",crate::widgets::DISCS),
    }
}
fn layout(w: &Widget, contrast: bool, nav: Nav, font_count: usize) -> Vec<Row> {
    let single = w.kind == "btbattery";
    let page = if single && nav.page == Page::Place { Page::Look } else { nav.page };
    let mut top = vec![Row::Head];
    let mut body = Vec::new();
    let mut end = Vec::new();
    match page {
        Page::Font => {
            top.push(Row::FontSearch);
            body.extend((0..font_count).map(Row::FontOption));
            if body.is_empty() { body.push(Row::FontEmpty); }
        }
        Page::Faces(analog) => {
            top.push(Row::Tabs(true));
            for &k in if analog { ANALOG } else { DIGITAL } { body.push(Row::Face(k)); }
        }
        Page::Ink(key) => {
            for r in rows(w, contrast) {
                if ink_key(&r).is_some_and(|(_, k)| k == key) { body.push(r); }
            }
        }
        Page::Choice(key) => {
            let (_,key,list)=choices(key);
            body.extend(list.iter().map(|(value,name)|Row::Opt(key,value,name)));
        }
        Page::Cover => {
            body.push(Row::Seg("слева","disc",crate::widgets::DISCS));
            body.push(Row::Switch("пиксельная обложка","pixel_art",w.pixel_art));
        }
        Page::Look | Page::Place => {
            if !single { top.push(Row::Tabs(false)); }
            for r in rows(w, contrast) {
                if matches!(r, Row::Head | Row::Foot | Row::Sec(_) | Row::Seg(_, "clock_type", _)) {continue;}
                let cat = category(&r);
                if page==Page::Look {
                    match &r {
                        Row::Seg(_, "look", _) => {body.push(Row::StyleLink);continue;}
                        Row::Seg(_, "disc", _) => {body.push(Row::ChoiceLink("слева","disc"));continue;}
                        Row::Switch(_, "pixel_art", _) => continue,
                        Row::Seg(_, "progress", _) => {body.push(Row::ChoiceLink("полоса прогресса","progress"));continue;}
                        Row::Seg(label,key @ ("plate_shape"|"plate_tone"|"plate_shadow"),_) => {
                            if nav.plate_open {body.push(Row::ChoiceLink(label,key));}
                            continue;
                        }
                        _=>{}
                    }
                }
                if page == Page::Look && matches!(r, Row::Switch(_, "frame", _)) {
                    body.push(Row::PlateLink); continue;
                }
                if cat != page && !single { continue; }
                if matches!(r, Row::Faces) { body.push(Row::StyleLink); }
                else if let Some((label, key))=ink_key(&r) { body.push(Row::InkLink(label,key)); }
                else { body.push(r); }
            }
            if page == Page::Look && crate::widget_fonts::supports(w) {
                let pos = body.iter().position(|r| matches!(r, Row::PlateLink)).unwrap_or(body.len());
                body.insert(pos, Row::FontLink);
            }
            end.push(Row::Foot);
        }
    }
    // Не обрезаем строки на низком выходе: страницы меняются кнопками и клавиатурой.
    // Образец и цвет рядом, затем переключатели конкретного оформления.
    if page == Page::Look && is_clock(w) {
        if let Some(i)=body.iter().position(|r| matches!(r,Row::InkLink(_, "color"))) {
            let item=body.remove(i); let pos=usize::from(matches!(body.first(),Some(Row::StyleLink)));
            body.insert(pos,item);
        }
        if let Some(i) = body.iter().position(|r| matches!(r, Row::FontLink)) {
            let item = body.remove(i);
            let pos = body.iter().position(|r| matches!(r, Row::InkLink(_, "color"))).map_or(0, |i| i + 1);
            body.insert(pos, item);
        }
    }
    let chrome = top.iter().chain(end.iter()).map(|r|row_h(r,w)).sum::<i32>() + PAD + 12;
    let available = (nav.height - chrome).max(0);
    let available = if page == Page::Font { available.min(7 * 30 + 32) } else { available };
    if body.iter().map(|r|row_h(r,w)).sum::<i32>() > available {
        let cap = (available - 32).max(1);
        let mut pages = vec![Vec::new()];
        let mut used = 0;
        for r in body {
            let h = row_h(&r,w);
            if used > 0 && used + h > cap { pages.push(Vec::new()); used=0; }
            pages.last_mut().unwrap().push(r);
            used += h;
        }
        let n=pages.len(); let i=nav.part.min(n-1);
        top.append(&mut pages[i]);
        end.insert(0, Row::Pager(i,n));
    } else { top.append(&mut body); }
    top.append(&mut end);
    top
}

/// Общая рамка и для изменения страницы, и для захвата за шапку.
pub(crate) fn panel_position(pos:(i32,i32), size:(i32,i32), output:(i32,i32)) -> (i32,i32) {
    (pos.0.clamp(4,(output.0-size.0-8).max(4)),pos.1.clamp(4,(output.1-size.1-8).max(4)))
}
pub(crate) fn page_step(m:&crate::menu::MenuState, sign:i32) -> Option<&'static str> {
    layout(m.panel.as_ref()?,true,m.nav,m.widget_fonts.options.len()).into_iter().find_map(|r|match r {
        Row::Pager(i,n) if sign>0 && i+1<n=>Some("next"),Row::Pager(i,_) if sign<0 && i>0=>Some("prev"),_=>None,
    })
}

pub(crate) fn focusable(a: &Act) -> bool {
    matches!(a, Act::WSet(..) | Act::WFont(..) | Act::WFontFocus | Act::WDel(_) | Act::GridSizeMenu(_) | Act::TimerVol(_) | Act::TimerTest(_))
}

fn row_h(r: &Row, _w: &Widget) -> i32 {
    match r {
        Row::Head => 42,
        Row::Sec(_) => 28,
        Row::Tabs(_) => 44,
        Row::StyleLink => 82,
        Row::Plates => 72,
        Row::ChoiceLink(_, "plate_shape" | "plate_tone" | "plate_shadow") => 34,
        Row::Pager(..) => 32,
        Row::Face(_) => 40,
        Row::FontOption(_) | Row::FontEmpty => 30,
        Row::PhotoAuto(custom) => ROW + if *custom { 34 } else { 0 },
        Row::Colors => 96,
        Row::Volume => 48,
        Row::Foot => 50,
        _ => ROW,
    }
}

/// размер окна (с полем под тень, как у меню)
pub fn size(w: &Widget, nav: Nav, font_count: usize) -> (i32, i32) {
    let h: i32 = layout(w, true, nav, font_count).iter().map(|r| row_h(r, w)).sum::<i32>() + PAD;
    (LW + 2 * PAD + 4, h + 8)
}

/// текущее значение настройки по ключу (пустые поля подложки — их значения по умолчанию)
fn cur<'a>(w: &'a Widget, key: &str) -> &'a str {
    let or = |v: &'a str, d: &'static str| if v.is_empty() { d } else { v };
    match key {
        "photo_tone" => &w.photo.tone,
        "photo_auto" => w.photo.interval_mode(),
        "photo_pixel" => match w.photo.pixel {2 => "2",3 => "3",4 => "4", _ => "1"},
        "source" => &w.source,
        "style" => &w.style,
        "anim" => &w.anim,
        "size" => &w.size,
        "layer" => &w.kind,
        "clock_type" => {
            if is_analog(crate::widgets::clock_style_of(w)) {
                "analog"
            } else {
                "digital"
            }
        }
        "look" => crate::widgets::media_look(w),
        "terminal_ink" => if w.terminal_black { "black" } else { "white" },
        "expressive_hours" => &w.expressive_hours_color,
        "expressive_minutes" => &w.expressive_minutes_color,
        "tile_direction" => if w.tile_clock.vertical { "vertical" } else { "horizontal" },
        "tile_hour_color" => &w.tile_clock.hour_color,
        "tile_minute_color" => &w.tile_clock.minute_color,
        "tile_second_color" => &w.tile_clock.second_color,
        "progress" => or(&w.progress, "snake"),
        "disc" => or(&w.disc, "cover"),
        "plate_shape" => plate_shape(w),
        "plate_tone" => plate_tone(w),
        "plate_shadow" => plate_shadow(w),
        _ => "",
    }
}

pub fn draw(ui: &mut Ui, st: &State, id: u32, sw: i32, sh: i32) -> Option<R> {
    let t = ui.t;
    let w = st.set.widgets.iter().find(|w| w.id == id)?.clone();
    let fr = R::new(0, 0, sw - 4, sh - 8);
    ui.cv
        .pxbox(fr, &BoxStyle::new(t.panel, t.border).shadow(4));
    ui.zone(fr, Act::Block, Cur::Default);
    let set = |k: &'static str, v: &'static str| Act::WSet(id, k, v);
    let x0 = PAD;
    let cx = x0 + LW - CW;
    let mut y = 0;
    let menu = st.menu.as_ref()?;
    for row in layout(&w, st.set.widget_contrast, menu.nav, menu.widget_fonts.options.len()) {
        let h = row_h(&row, &w);
        match &row {
            Row::Head => {
                let nav = st.menu.as_ref()?.nav;
                let title = match nav.page {
                    Page::Faces(_) => "циферблат", Page::Ink(_) => "цвет", Page::Font => "шрифт",
                    Page::Cover => "оформление слева", Page::Choice(key)=>choices(key).0, _ => name_of(KINDS,&w.kind),
                };
                let head=R::new(1,1,fr.w-2,h-1);
                ui.cv.fill(head,t.surface);
                ui.zone(head,Act::EditBarDrag,Cur::Grab);
                // Видимая ручка не отбирает место у названия; вся пустая шапка за неё работает.
                for j in 0..2 {for i in 0..3 {
                    ui.cv.fill(R::new(fr.right()-62+i*4,head.cy()-3+j*4,2,2),t.text_dim);
                }}
                if nav.detail() {
                    ui.button(R::new(3,3,36,h-6),"","left",Tone::Ghost,false,true,set("_panel","look"));
                } else {ui.cv.icon_in(kind_icon(&w.kind), R::new(3,3,36,h-6),2,t.red);}
                let tw=ui.text_in(crate::font::px(19), R::new(42,0,LW-90,h),title,t.text_hi);
                if !nav.detail() {
                    ui.text_in(crate::font::px(14),R::new(52+tw,0,(LW-112-tw).max(0),h),"настройки виджета",t.text_dim);
                }
                ui.button(R::new(fr.w-39,3,36,h-6),"","close",Tone::Ghost,false,true,set("close",""));
            }
            Row::Tabs(family) => {
                let page = st.menu.as_ref()?.nav.page;
                let (names, cmds, active) = if *family {
                    (["цифровые","стрелочные"],["digital","analog"],usize::from(page == Page::Faces(true)))
                } else { (["оформление","размещение"],["look","place"],usize::from(page == Page::Place)) };
                ui.cv.fill(R::new(1,y+h-5,fr.w-2,1),t.border);
                for i in 0..2 {
                    let r=R::new(x0+i as i32*124,y,124,h-4);
                    let on=i==active;
                    if ui.hover(r) { ui.cv.fill(r.inset(2),t.surface_hi); }
                    ui.text_center(PX,r,names[i],if on {t.text_hi} else {t.text_dim});
                    if on { ui.cv.fill(R::new(r.x,r.bottom()-2,r.w,2),t.red); }
                    ui.zone(r,set("_panel",cmds[i]),Cur::Pointer);
                }
            }
            Row::StyleLink => {
                let r=R::new(x0,y+6,LW,h-12);
                ui.cv.pxbox(r,&BoxStyle::new(if ui.hover(r){t.surface_hi}else{t.surface},t.border));
                let specimen=R::new(r.x+7,r.y+6,96,r.h-12);
                ui.cv.pxbox(specimen,&BoxStyle::new(t.code_bg,t.border));
                // Настоящий циферблат, а не случайный шрифт-заглушка.
                let ink=widget_color(&t,st,&w);
                ui.cv.push_clip(specimen.inset(3));
                let media=w.kind=="media";
                if media {
                    // Небольшой схематичный образец, без запуска плеера или получения обложки.
                    let q=specimen.inset(6);
                    match crate::widgets::media_look(&w) {
                        "eq" => for (i,f) in [5,13,22,10,16,6,20,12,8].iter().enumerate() {
                            ui.cv.fill(R::new(q.x+i as i32*8,q.bottom()-f,5,*f),ink);
                        },
                        "dot" => { for i in 0..7 {for j in 0..4 {
                            if (i+j)%3!=0{ui.cv.fill(R::new(q.x+i*8,q.y+j*7,4,4),ink);}
                        }} }
                        "cover" => ui.cv.icon_in("music",q,4,ink),
                        _ => {
                            ui.cv.fill(R::new(q.x,q.y+3,28,28),t.surface_hi);
                            ui.cv.icon_in("music",R::new(q.x,q.y+3,28,28),2,ink);
                            for (dy,len) in [(7,37),(13,23),(24,42)] {
                                ui.cv.fill(R::new(q.x+34,q.y+dy,len,2),if dy==7{t.text_hi}else{t.text_dim});
                            }
                            ui.cv.fill(R::new(q.x+34,q.y+24,18,2),ink);
                        }
                    }
                } else {crate::widgets::clock_fit(ui,&w,specimen.inset(4),ink);}
                ui.cv.pop_clip();
                ui.text_in(crate::font::px(14),R::new(r.x+117,r.y+7,r.w-150,20),if media{"стиль плеера"}else{"циферблат"},t.text_dim);
                ui.text_in(crate::font::px(20),R::new(r.x+117,r.y+27,r.w-150,29),if media{name_of(crate::widgets::MEDIA_LOOKS,crate::widgets::media_look(&w))}else{name_of(CLOCK_STYLES,crate::widgets::clock_style_of(&w))},t.text_hi);
                ui.cv.icon_in("right",R::new(r.right()-28,r.y+5,23,r.h-10),2,t.text_dim);
                ui.zone(r,set("_panel",if media{"look_media"}else{"faces"}),Cur::Pointer);
            }
            Row::InkLink(label,key) => {
                let r=R::new(x0,y,LW,h-1);
                let current=if *key=="color"{w.color.as_str()}else{cur(&w,key)};
                let ink = match *key {
                    "color" => widget_color(&t, st, &w),
                    "expressive_hours" => crate::widgets::expressive_inks(&t,&w)[0],
                    "expressive_minutes" => crate::widgets::expressive_inks(&t,&w)[1],
                    "tile_hour_color" => w.tile_clock.colors(&t)[0],
                    "tile_minute_color" => w.tile_clock.colors(&t)[1],
                    _ => w.tile_clock.colors(&t)[2],
                };
                let name = match current {
                    "wall" => "из обоев", "" | "auto" => "из темы", s if s.starts_with('#') => s,
                    s => name_of(COLORS, s),
                };
                if ui.hover(r) {ui.cv.fill(r,t.surface_hi);}
                let title = if *key=="color" && is_clock(&w) {"цвет цифр"} else {*label};
                ui.text_in(PX,R::new(x0,y,LW/2,h),title,t.text);
                let tw=ui.f.width(PX,crate::i18n::tr(name)).min(LW/2-34);
                let xx=r.right()-28-tw;
                ui.cv.fill(R::new(xx-21,r.cy()-7,14,14),t.text_dim);
                ui.cv.fill(R::new(xx-20,r.cy()-6,12,12),ink);
                ui.text_in(PX,R::new(xx,y,tw+3,h),name,t.text_hi);
                ui.cv.icon_in("right",R::new(r.right()-19,y,19,h),2,t.text_dim);
                ui.zone(r,set("_panel",key),Cur::Pointer);
                ui.cv.fill(R::new(x0,y+h-1,LW,1),t.border);
            }
            Row::FontLink => {
                let r = R::new(x0, y, LW, h - 1);
                if ui.hover(r) { ui.cv.fill(r, t.surface_hi); }
                ui.text_in(PX, R::new(x0, y, 147, h), "шрифт", t.text);
                let name = crate::widget_fonts::label(&w.font_family);
                let limit = LW - 180;
                let width = ui.f.width(PX, name).min(limit);
                ui.cv.text_in(ui.f, PX, R::new(r.right()-28-width,y,width,h), name, t.text_hi);
                ui.cv.icon_in("right", R::new(r.right()-19,y,19,h), 2, t.text_dim);
                ui.zone(r, set("_panel","font"), Cur::Pointer);
                ui.cv.fill(R::new(x0,y+h-1,LW,1),t.border);
            }
            Row::FontSearch => {
                ui.field(R::new(x0, y+5, LW, h-8), &menu.widget_fonts.query, "поиск шрифта",
                    st.field_focus == Some("w_font_search"), false, Act::WFontFocus);
            }
            Row::FontOption(i) => {
                let name = &menu.widget_fonts.options[*i];
                let r = R::new(x0, y+1, LW, h-2);
                let on = name.eq_ignore_ascii_case(&w.font_family);
                if on || ui.hover(r) { ui.cv.fill(r, t.surface_hi); }
                if on {
                    ui.cv.fill(R::new(x0, r.y, 3, r.h), t.red);
                    ui.cv.icon_in("check", R::new(r.right()-33,r.y,28,r.h), 2, t.red);
                }
                ui.cv.text_in(ui.f, PX, R::new(r.x+12,y,LW-55,h),
                    crate::widget_fonts::label(name), if on {t.text_hi} else {t.text});
                ui.zone(r, Act::WFont(id, name.clone()), Cur::Pointer);
            }
            Row::FontEmpty => {
                ui.text_center(PX, R::new(x0,y,LW,h), "ничего не нашлось", t.text_dim);
            }
            Row::PlateLink => {
                let r=R::new(x0,y+2,LW,h-3);
                ui.cv.pxbox(r,&BoxStyle::new(t.surface,t.border));
                ui.text_in(PX,R::new(x0+10,y,LW/2,h),"подложка",t.text_hi);
                switch(ui,R::new(r.right()-46,r.cy()-10,36,20),w.frame);
                ui.zone(r,set("frame",""),Cur::Pointer);
            }
            Row::Plates => {
                let now=plate_preset(&w);
                let (gap,n)=(8,PLATES.len() as i32);
                let bw=(LW-gap*(n-1))/n;
                for (i,&(key,name,[shape,tone,shadow])) in PLATES.iter().enumerate() {
                    let r=R::new(x0+i as i32*(bw+gap),y+6,bw,h-12);
                    let (on,hov)=(now==Some(key),ui.hover(r));
                    ui.cv.pxbox(r,&BoxStyle::new(if on||hov{t.surface_hi}else{t.surface},
                        if on{t.red}else if hov{t.text_dim}else{t.border}));
                    // образец рисует сам виджет: подложка на пёстром фоне, чтобы стекло было видно
                    let back=R::new(r.x+6,r.y+6,r.w-12,r.h-28);
                    ui.cv.push_clip(back);
                    for j in 0..=back.h/6 { for k in 0..=back.w/6 {
                        let c=if (j+k)%2==0 {t.text_faint} else {t.text_dim};
                        ui.cv.fill(R::new(back.x+k*6,back.y+j*6,6,6),c.fade(0.55));
                    }}
                    let mut sample=Widget::new(id,"clock");
                    sample.frame=true;
                    sample.plate_shape=shape.into();
                    sample.plate_tone=tone.into();
                    sample.plate_shadow=shadow.into();
                    crate::widgets::panel(ui,&sample,R::new(back.x+back.w/2-32,back.y+5,64,back.h-12));
                    ui.cv.pop_clip();
                    ui.text_center(PX,R::new(r.x,r.bottom()-22,r.w,21),name,if on{t.text_hi}else{t.text});
                    ui.zone(r,set("plate",key),Cur::Pointer);
                }
            }
            Row::PlateMore => {
                let r=R::new(x0,y,LW,h);
                let open=menu.nav.plate_open;
                if ui.hover(r){ui.cv.fill(r,t.surface_hi);}
                ui.text_in(PX,R::new(x0,y,LW-150,h),"настроить вручную",t.text);
                if plate_preset(&w).is_none() {
                    ui.text_right(PX,R::new(r.right()-150,y,112,h),"своя",t.text_hi);
                }
                ui.cv.icon_in(if open{"up"}else{"down"},R::new(r.right()-19,y,18,h),2,t.text_dim);
                ui.zone(r,set("_panel","plate"),Cur::Pointer);
            }
            Row::ChoiceLink(label,key) => {
                let r=R::new(x0,y,LW,h);
                let (_,kk,list)=choices(key);
                let label2=crate::i18n::tr(name_of(list,cur(&w,kk)));
                let sub=key.starts_with("plate_");
                let ind=if sub{10}else{0};
                let value=if *key=="disc" && w.pixel_art { crate::tf!("{} · пиксельная","{} · pixelated",label2) }else{label2.into()};
                if sub || ui.hover(r){ui.cv.fill(r,if ui.hover(r){t.surface_hi}else{t.surface});}
                ui.text_in(PX,R::new(x0+ind,y,153-ind,h),label,if sub{t.text_dim}else{t.text});
                ui.text_right(PX,R::new(x0+157,y,LW-187-ind,h),&value,t.text_hi);
                ui.cv.icon_in("right",R::new(r.right()-19-ind,y,18,h),2,t.text_dim);
                ui.zone(r,set("_panel",key),Cur::Pointer);
            }
            Row::Opt(key,value,name) => {
                let r=R::new(x0,y+2,LW,h-4); let on=*value==cur(&w,key);
                if on || ui.hover(r){ui.cv.fill(r,if on{t.surface_hi}else{t.surface});}
                if on{ui.cv.fill(R::new(x0,r.y,3,r.h),t.red);ui.cv.icon_in("check",R::new(r.right()-33,r.y,28,r.h),2,t.red);}
                ui.text_in(PX,R::new(r.x+12,y,LW-55,h),name,t.text);
                ui.zone(r,set(key,value),Cur::Pointer);
            }
            Row::Face(k) => {
                let r=R::new(x0,y+2,LW,h-4); let on=*k==crate::widgets::clock_style_of(&w);
                if on || ui.hover(r) {ui.cv.fill(r,if on{t.surface_hi}else{t.surface});}
                if on { ui.cv.fill(R::new(x0,y+2,3,r.h),t.red); ui.cv.icon_in("check",R::new(r.right()-32,r.y,28,r.h),2,t.red); }
                ui.text_in(PX,R::new(x0+13,y,LW-58,h),name_of(CLOCK_STYLES,k),if on {t.text_hi}else{t.text});
                ui.zone(r,set("style",k),Cur::Pointer);
            }
            Row::Pager(i,n) => {
                let bar=R::new(x0,y+2,LW,h-4);
                ui.text_center(PX,bar,&format!("{} / {}",i+1,n),t.text_dim);
                ui.button(R::new(bar.x,bar.y,54,bar.h),"","left",Tone::Ghost,false,*i>0,set("_panel","prev"));
                ui.button(R::new(bar.right()-54,bar.y,54,bar.h),"","right",Tone::Ghost,false,i+1<*n,set("_panel","next"));
            }
            Row::Sec(s) => {
                ui.cv.fill(R::new(x0, y + 15, 4, 4), t.red);
                ui.text_in(PX, R::new(x0 + 10, y + 7, LW, 20), s, t.red);
            }
            Row::Seg(label, key, list) => {
                ui.text_in(PX, R::new(x0, y, cx - x0 - 8, h), label, t.text);
                seg(ui, &w, R::new(cx, y + 4, CW, h - 8), key, list, id);
            }
            Row::Switch(label, key, on) => {
                let r=R::new(x0,y,LW,h);
                let label=if *key=="date"{"показывать дату"}else if *key=="auto"{"автопозиция"}else{*label};
                if ui.hover(r){ui.cv.fill(r,t.surface_hi);}
                ui.text_in(PX, R::new(x0, y, LW-56, h), label, t.text);
                switch(ui, R::new(x0+LW-36,r.cy()-10,36,20), *on);
                ui.zone(r,set(key,""),Cur::Pointer);
            }
            Row::Size => {
                ui.text_in(PX,R::new(x0,y,cx-x0-8,h),"размер",t.text);
                let size=crate::widget_editor::size_label(st,&w);
                ui.button(R::new(cx,y+4,CW,h-8),&size,"down",Tone::Plain,false,true,Act::GridSizeMenu(id));
            }
            Row::TileColor(label, key, role, legacy) => {
                use crate::widget_clock_tiles::{TileClock, AUTO};
                ui.text_in(PX, R::new(x0, y, cx - x0 - 8, h), label, t.text);

                let current = cur(&w, key);
                let from_theme = TileClock::default().colors(&t)[*role];
                let auto = R::new(cx, y + 6, 84, h - 12);
                let selected = current == AUTO;
                let hovered = ui.hover(auto);
                let border = if selected { t.red } else if hovered { t.text_dim } else { t.border };
                ui.cv.pxbox(
                    auto,
                    &BoxStyle::new(if hovered { t.surface_hi } else { t.code_bg }, border),
                );
                ui.text_in(
                    PX,
                    R::new(auto.x + 7, auto.y, auto.w - 28, auto.h),
                    "из темы",
                    if selected { t.text_hi } else { t.text },
                );
                ui.cv.fill(R::new(auto.right() - 19, auto.cy() - 6, 12, 12), from_theme);
                ui.zone(auto, set(key, AUTO), Cur::Pointer);

                let choices = [
                    *legacy, "#53535b", "#2875cb", "#11776b", "#a248ad", "#e9ab4c", "#e96b70",
                ];
                let gap = 4;
                let start = auto.right() + 6;
                let bw = (cx + CW - start - (choices.len() as i32 - 1) * gap) / choices.len() as i32;
                for (i, chosen) in choices.into_iter().enumerate() {
                    let r = R::new(start + i as i32 * (bw + gap), auto.y, bw, auto.h);
                    let on = current.eq_ignore_ascii_case(chosen);
                    let rim = if on { t.text_hi } else if ui.hover(r) { t.text_dim } else { t.border };
                    ui.cv.fill(r, rim);
                    ui.cv.fill(r.inset(if on { 3 } else { 1 }), color(&t, chosen));
                    ui.zone(r, set(key, chosen), Cur::Pointer);
                }
            }
            Row::ExpressiveColor(label, key, role) => {
                ui.text_in(PX, R::new(x0, y, cx - x0 - 8, h), label, t.text);
                let current = cur(&w, key);
                let def = crate::widgets::expressive_inks(&t, &Widget::default())[*role];
                let choices = [
                    ("", def), ("accent", t.red), ("#ddbbf9", crate::gfx::C::hex(0xddbbf9)),
                    ("#a8cffa", crate::gfx::C::hex(0xa8cffa)), ("coral", color(&t, "coral")),
                    ("teal", color(&t, "teal")), ("text", t.text),
                ];
                let gap = 5;
                let bw = (CW - (choices.len() as i32 - 1) * gap) / choices.len() as i32;
                for (i, (value, fill)) in choices.into_iter().enumerate() {
                    let r = R::new(cx + i as i32 * (bw + gap), y + 6, bw, h - 12);
                    let on = value == current;
                    let rim = if on { t.text_hi } else if ui.hover(r) { t.text_dim } else { t.border };
                    ui.cv.fill(r, rim);
                    ui.cv.fill(r.inset(if on { 3 } else { 1 }), fill);
                    ui.zone(r, set(key, value), Cur::Pointer);
                }
            }
            Row::Colors => {
                ui.text_in(PX, R::new(x0, y, cx - x0 - 8, 32), "цвет", t.text);
                // 2 ряда по 6 готовых цветов
                let cols = 6;
                let gap = 6;
                let bw = (CW - (cols - 1) * gap) / cols;
                for (i, (k, _)) in COLORS.iter().enumerate() {
                    let col = i as i32 % cols;
                    let row_i = i as i32 / cols;
                    let r = R::new(cx + col * (bw + gap), y + 6 + row_i * 27, bw, 22);
                    let on = w.color == *k;
                    let hov = ui.hover(r);
                    ui.cv.fill(
                        r,
                        if on {
                            t.text_hi
                        } else if hov {
                            t.text_dim
                        } else {
                            t.border
                        },
                    );
                    ui.cv.fill(r.inset(if on { 3 } else { 1 }), color(&t, k));
                    ui.zone(R::new(r.x,r.y-2,r.w,r.h+4), set("color", k), Cur::Pointer);
                }
                // нижний ряд: кнопка «из обоев» и поле своего #hex
                let ry = y + 62;
                let wall_r = R::new(cx, ry, 89, 26);
                let wall_on = w.color == "wall";
                let wall_hov = ui.hover(wall_r);
                ui.cv.pxbox(
                    wall_r,
                    &BoxStyle::new(
                        if wall_on {
                            t.red
                        } else if wall_hov {
                            t.surface_hi
                        } else {
                            t.code_bg
                        },
                        if wall_on {
                            t.red
                        } else if wall_hov {
                            t.text_dim
                        } else {
                            t.border
                        },
                    ),
                );
                let tint = st.widget_tint.get(&id).copied().unwrap_or(t.red);
                let sw_r = R::new(wall_r.x + 6, ry + 6, 14, 14);
                ui.cv.fill(sw_r, if wall_on { t.on_accent } else { t.border });
                ui.cv.fill(sw_r.inset(1), tint);
                ui.text_in(
                    PX,
                    R::new(sw_r.right() + 6, ry, wall_r.w - 28, 26),
                    "из обоев",
                    if wall_on { t.on_accent } else { t.text },
                );
                ui.zone(wall_r, set("color", "wall"), Cur::Pointer);

                // образец, поле ввода #hex и кнопка применения
                let hx = wall_r.right() + 8;
                let box_r = R::new(hx, ry + 1, 24, 24);
                let hex_on = w.color.starts_with('#');
                let preview = crate::theme::parse_hex(&st.w_hex.text)
                    .map(|rgb| crate::gfx::C(0xff00_0000 | rgb))
                    .unwrap_or_else(|| widget_color(&t, st, &w));
                ui.cv.fill(box_r, if hex_on { t.text_hi } else { t.border });
                ui.cv.fill(box_r.inset(if hex_on { 2 } else { 1 }), preview);
                let fx = box_r.right() + 6;
                let fw = cx + CW - fx - 30;
                let focused = st.field_focus == Some("w_hex");
                ui.field(
                    R::new(fx, ry, fw, 26),
                    &st.w_hex,
                    "#hex",
                    focused,
                    false,
                    Act::WSet(id, "hex_focus", ""),
                );
                let hex_valid = crate::theme::parse_hex(&st.w_hex.text).is_some()
                    || crate::theme::parse_hex(&format!("#{}", st.w_hex.text.trim())).is_some();
                ui.button(
                    R::new(cx + CW - 26, ry, 26, 26),
                    "",
                    "check",
                    if hex_valid { Tone::Primary } else { Tone::Plain },
                    false,
                    true,
                    Act::WSet(id, "hex_apply", ""),
                );
            }
            Row::PhotoAuto(custom) => {
                ui.text_in(PX, R::new(x0, y, cx - x0 - 8, ROW), "автосмена", t.text);
                seg(ui, &w, R::new(cx, y + 6, CW, 28), "photo_auto", crate::widget_photo::TIMES, id);
                if *custom {
                    let ty = y + ROW;
                    let focused = st.field_focus == Some("w_photo_minutes");
                    let mut minutes = crate::ui::Field::default();
                    minutes.set(&w.photo.minutes().to_string());
                    ui.text_in(PX, R::new(x0, ty, cx - x0 - 8, 28), "интервал", t.text);
                    ui.field(
                        R::new(cx, ty, 92, 28),
                        if focused { &menu.photo_minutes } else { &minutes },
                        "1–999",
                        focused,
                        false,
                        set("photo_minutes_focus", ""),
                    );
                    ui.text_in(PX, R::new(cx + 102, ty, CW - 102, 28), "минут", t.text_dim);
                }
            }
            Row::Faces => unreachable!("список преобразован в layout"),
            Row::Volume => {
                let v = format!("{:.0}%", w.volume * 100.0);
                ui.slider(
                    R::new(x0, y + 2, LW - 120, 40),
                    "громкость сигнала",
                    w.volume,
                    &v,
                    20,
                    Act::TimerVol(id),
                );
                ui.button(
                    R::new(x0 + LW - 110, y + 14, 110, 26),
                    "прослушать",
                    "play",
                    Tone::Plain,
                    false,
                    true,
                    Act::TimerTest(id),
                );
            }
            Row::Foot => {
                ui.cv.fill(R::new(x0, y + 8, LW, 1), t.border);
                let by = y + 18;
                ui.button(
                    R::new(x0, by, 110, 26),
                    "сбросить",
                    "reboot",
                    Tone::Ghost,
                    false,
                    true,
                    set("reset", ""),
                );
                let mut bx = x0 + LW;
                for (icon, act, tone) in [
                    ("trash", Act::WDel(id), Tone::Ghost),
                    (if w.on { "eye" } else { "eye_off" }, set("on", ""), Tone::Ghost),
                    ("copy", set("dup", ""), Tone::Ghost),
                ] {
                    bx -= 32;
                    let hit=R::new(bx,by-3,32,32);
                    let tone=if icon=="trash" && ui.hover(hit){Tone::Danger}else{tone};
                    ui.button(hit, "", icon, tone, false, true, act);
                    bx -= 4;
                }
            }
        }
        y += h;
    }
    if let Some(i)=st.menu.as_ref()?.cur {
        if let Some(z)=ui.zones.iter().filter(|z|focusable(&z.act)).nth(i) {
            ui.cv.outline(z.r.inset(1),t.text_hi,1);
        }
    }
    Some(R::new(0, 0, sw, sh))
}

/// сегменты в одну полосу; не влезают подписи — листалка «‹ значение ›»
fn seg(
    ui: &mut Ui,
    w: &Widget,
    r: R,
    key: &'static str,
    list: &'static [(&'static str, &'static str)],
    id: u32,
) {
    let t = ui.t;
    let now = cur(w, key);
    let n = list.len() as i32;
    let sw = r.w / n.max(1);
    let fits = list
        .iter()
        .all(|(_, nm)| ui.f.width(PX, crate::i18n::tr(nm)) + 12 <= sw);
    ui.cv.pxbox(r, &BoxStyle::new(t.code_bg, t.border));
    if fits {
        for (i, (k, nm)) in list.iter().enumerate() {
            let i = i as i32;
            let s = R::new(
                r.x + i * sw,
                r.y,
                if i == n - 1 { r.w - i * sw } else { sw },
                r.h,
            );
            let on = *k == now;
            let hov = ui.hover(s);
            if on {
                ui.cv.fill(s.inset(2), t.red);
            } else if hov {
                ui.cv.fill(s.inset(2), t.surface_hi);
            }
            ui.text_center(PX, s, nm, if on { t.on_accent } else { t.text });
            ui.zone(s, Act::WSet(id, key, k), Cur::Pointer);
        }
        return;
    }
    // листалка: стрелки по краям, значение посередине
    let i = list.iter().position(|(k, _)| *k == now).unwrap_or(0);
    let prev = list[(i + list.len() - 1) % list.len()].0;
    let next = list[(i + 1) % list.len()].0;
    let l = R::new(r.x, r.y, 26, r.h);
    let rr = R::new(r.right() - 26, r.y, 26, r.h);
    for (b, icon, v) in [(l, "left", prev), (rr, "right", next)] {
        let hov = ui.hover(b);
        if hov {
            ui.cv.fill(b.inset(2), t.surface_hi);
        }
        ui.cv.icon(
            icon,
            b.x + (b.w - 14) / 2,
            b.y + (b.h - 14) / 2,
            2,
            if hov { t.red } else { t.text_dim },
        );
        ui.zone(b, Act::WSet(id, key, v), Cur::Pointer);
    }
    ui.text_center(
        PX,
        R::new(l.right(), r.y, rr.x - l.right(), r.h),
        list[i].1,
        t.text_hi,
    );
}

/// переключатель: дорожка и пиксельный бегунок
fn switch(ui: &mut Ui, r: R, on: bool) {
    let t = ui.t;
    let hov = ui.hover(r);
    ui.cv.pxbox(
        r,
        &BoxStyle::new(
            if on { t.red } else { t.code_bg },
            if on {
                t.red
            } else if hov {
                t.text_dim
            } else {
                t.border
            },
        ),
    );
    let k = r.h - 8;
    let kx = if on { r.right() - 4 - k } else { r.x + 4 };
    ui.cv.fill(
        R::new(kx, r.y + 4, k, k),
        if on { t.on_accent } else { t.text_dim },
    );
}

#[cfg(test)]
mod presentation_tests {
    use super::*;
    use std::{collections::BTreeSet, path::PathBuf};
    fn actions(row:&Row)->BTreeSet<&'static str>{
        match row {
            Row::Seg(_,k,_)|Row::Switch(_,k,_)|Row::TileColor(_,k,..)|Row::ExpressiveColor(_,k,..)=>[*k].into(),
            Row::Size=>["size"].into(),Row::Volume=>["volume"].into(),Row::Colors=>["color"].into(),
            Row::Faces=>["style"].into(),Row::PhotoAuto(_)=>["photo_auto"].into(),_=>BTreeSet::new()
        }
    }

    #[test]
    fn photo_custom_entry_shares_the_slideshow_row_on_small_outputs() {
        let mut photo = Widget::new(1, "photo");
        let nav = Nav { height: 324, ..Nav::default() };
        assert!(layout(&photo, true, nav, 0).iter().any(|r| matches!(r, Row::PhotoAuto(false))));
        photo.photo.set_interval_mode("custom");
        assert!(layout(&photo, true, nav, 0).iter().any(|r| matches!(r, Row::PhotoAuto(true))));
        assert!(size(&photo, nav, 0).1 <= nav.height);
        assert!(layout(&photo, true, Nav {page: Page::Place, ..nav}, 0)
            .iter().all(|r| !matches!(r, Row::PhotoAuto(_))));
    }

    #[test]
    fn drag_and_page_growth_keep_popup_on_output() {
        for (ow,oh) in [(1280,688),(640,328),(1920,1048)] {
            let frame=(434,274);
            let start=panel_position((ow-8,oh-6),frame,(ow,oh));
            assert!(start.0+frame.0<=ow && start.1+frame.1<=oh);
            let dragged=panel_position((start.0+600,start.1-310),frame,(ow,oh));
            assert_eq!(dragged.1,4.max(start.1-310));
            let grown=(434,316);
            let grown_pos=panel_position((dragged.0+800,oh),grown,(ow,oh));
            assert_eq!(grown_pos,(ow-grown.0-8,oh-grown.1-8));
            assert_eq!(panel_position((-2000,-1000),frame,(ow,oh)),(4,4));
        }
    }

    #[test]
    fn all_original_controls_are_present_without_exposing_their_choices_on_open() {
        for kind in KINDS {
            for st in ["digits","matrix","monoblock","expressive","arc"] {
                for look in ["eq","card","dot","cover"] {
                    for has_plate in [false,true] {
                        let mut w=Widget::new(1,kind.0); w.style=st.into(); w.look=look.into();w.frame=has_plate;w.tile_clock.show_seconds=true;
                        let mut before:BTreeSet<_>=rows(&w,true).iter().flat_map(actions).collect();
                        before.remove("clock_type");  // Две вкладки поиска не меняют данные до выбора стиля.
                        let mut seen=BTreeSet::new();
                        for page in [Page::Look,Page::Place,Page::Cover,Page::Faces(false),Page::Faces(true),
                              Page::Ink("color"),Page::Ink("tile_hour_color"),Page::Ink("tile_minute_color"),Page::Ink("tile_second_color"),
                              Page::Ink("expressive_hours"),Page::Ink("expressive_minutes"),Page::Choice("look_media"),Page::Choice("progress"),
                              Page::Choice("plate_shape"),Page::Choice("plate_tone"),Page::Choice("plate_shadow")] {
                            let mut nav=Nav{page,plate_open:true,height:324,..Nav::default()};
                            for part in 0..5{
                                nav.part=part;
                                let rr=layout(&w,true,nav,0);
                                assert!(size(&w,nav,0).1<=324,"{} {:?}",kind.0,page);
                                for row in &rr{seen.extend(actions(row));match row{
                                    Row::Face(_)=>{seen.insert("style");}
                                    Row::PlateLink=>{seen.insert("frame");}
                                    Row::Opt(key,..)=>{seen.insert(*key);}
                                    _=>{}
                                }}
                                if !rr.iter().any(|r|matches!(r,Row::Pager(i,n) if i+1<*n)){break;}
                            }
                        }
                        assert!(before.is_subset(&seen),"{} {:?}",kind.0,before.difference(&seen).collect::<Vec<_>>());
                        let home=layout(&w,true,Nav::default(),0);
                        assert!(!home.iter().any(|r|matches!(r,Row::Colors|Row::Faces|Row::Face(_)|Row::TileColor(..)|Row::ExpressiveColor(..)|Row::Seg(_,"look"|"progress"|"disc",_))));
                    }
                }
            }
        }
        let mut w=Widget::new(2,"clock");w.style="monoblock".into();
        let original=w.clone();let mut nav=Nav::default();
        for cmd in ["faces","analog","digital","look","color","look","place"]{nav.go(&w,cmd);}
        assert_eq!(w,original);
        let b=Widget::new(3,"btbattery");
        assert!(!layout(&b,true,Nav::default(),0).iter().any(|r|matches!(r,Row::Tabs(..))));
    }

    #[test]
    fn widget_font_picker_keeps_search_and_all_choices_on_small_output() {
        let mut clock = Widget::new(7, "clock");
        clock.style = "digits".into();
        let mut nav = Nav { height: 324, ..Nav::default() };
        assert!(layout(&clock, true, Nav::default(), 0).iter().any(|r| matches!(r, Row::FontLink)));
        assert!((0..4).any(|part| layout(&clock, true, Nav { part, ..nav }, 0)
            .iter().any(|r| matches!(r, Row::FontLink))));
        nav.go(&clock, "font");
        let mut found = BTreeSet::new();
        for part in 0..15 {
            nav.part = part;
            let rows = layout(&clock, true, nav, 39);
            assert!(rows.iter().any(|r| matches!(r, Row::FontSearch)));
            assert!(size(&clock, nav, 39).1 <= 324);
            for row in rows {
                if let Row::FontOption(i) = row { found.insert(i); }
            }
        }
        assert_eq!(found, (0..39).collect());
        assert!(layout(&clock, true, nav, 0).iter().any(|r| matches!(r, Row::FontEmpty)));
        clock.style = "matrix".into();
        assert!(!layout(&clock, true, Nav::default(), 0).iter().any(|r| matches!(r, Row::FontLink)));
    }

    #[test]
    #[ignore="requires explicit isolated HOME/XDG directories and DejaVu Sans"]
    fn native_widget_font_picker_and_clock() {
        let home = PathBuf::from(std::env::var_os("HIKARI_PANEL_FIXTURE_HOME").unwrap()).canonicalize().unwrap();
        for var in ["HOME", "XDG_CONFIG_HOME", "XDG_STATE_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME"] {
            assert!(PathBuf::from(std::env::var_os(var).unwrap()).canonicalize().unwrap().starts_with(&home));
        }
        let mut clock = Widget::new(21, "clock");
        clock.style = "digits".into();
        clock.seconds = false;
        clock.date = Some(false);
        clock.font_family = "DejaVu Sans".into();
        let clock2 = Widget {id: 22, font_family: String::new(), ..clock.clone()};
        let mut set = crate::config::Settings::default();
        set.accent = "#8aaeaa".into();
        set.lang = "ru".into();
        set.widgets = vec![clock.clone(), clock2.clone()];
        crate::i18n::set(&set.lang);
        let mut st = State::new(set, crate::wm::Wm::default());
        let mut m = crate::menu::MenuState::new("synthetic", 0, 0, "", vec![]);
        m.widget = Some(clock.id);
        m.panel = Some(clock.clone());
        m.nav.go(&clock, "font");
        m.widget_fonts.query.set("DejaVu");
        m.widget_fonts.refresh();
        assert!(m.widget_fonts.options.contains(&clock.font_family));
        let mut shell = crate::font::Fonts::new();
        let mut desktop = crate::font::Fonts::new();
        let mut icons = crate::icons::Icons::new("");
        let mut chosen = crate::widget_fonts::Cache::default();
        let save = |buffer: &[u32], ww: i32, hh: i32, filename: &str| {
            let img = image::RgbaImage::from_fn(ww as u32, hh as u32, |x, y| {
                let p = buffer[(y*ww as u32+x) as usize];
                image::Rgba([(p>>16) as u8, (p>>8) as u8, p as u8, (p>>24) as u8])
            });
            img.save(home.join(filename)).unwrap();
        };
        let (ww, hh) = crate::menu::size(&m, &mut shell);
        let hh = hh + 4;
        st.menu = Some(m);
        st.field_focus = Some("w_font_search");
        let mut rgba = vec![0; (ww*hh) as usize];
        let mut ui = Ui {cv: crate::gfx::Canvas::new(&mut rgba,ww,hh),
            f: &mut shell, ic: &mut icons, t: st.t, zones: vec![], ptr: None,
            down:false, anim:false, blink:true,tr:crate::i18n::tr};
        crate::menu::draw(&mut ui,&st,ww,hh).unwrap();
        assert!(ui.zones.iter().any(|z| z.act == Act::WFont(clock.id, clock.font_family.clone())));
        assert!(ui.zones.iter().any(|z| z.act == Act::WFontFocus));
        drop(ui);
        save(&rgba, ww, hh, "widget-font-picker.png");

        let (ww, hh) = (400, 180);
        let mut raster = |w: &Widget| {
            let mut px = vec![0; (ww*hh) as usize];
            let f = chosen.pick(Some(w), false, 16, &mut shell, &mut desktop);
            let mut ui = Ui {cv: crate::gfx::Canvas::new(&mut px,ww,hh),
                f,ic:&mut icons,t:st.t,zones:vec![],ptr:None,down:false,anim:false,blink:false,tr:crate::i18n::tr};
            ui.cv.fill(R::new(0, 0, ww, hh), st.t.bg);
            crate::widgets::draw(&mut ui,&st,w.id,ww,hh);
            drop(ui);
            px
        };
        let before = raster(&clock2);
        let after = raster(&clock);
        assert_ne!(before, after);
        save(&before, ww, hh, "widget-font-before.png");
        save(&after, ww, hh, "widget-font-after.png");
    }

    #[test]
    #[ignore="requires explicit isolated HOME/XDG directories"]
    fn native_menu_draw_clock_and_complex_player_zones() {
        let home=PathBuf::from(std::env::var_os("HIKARI_PANEL_FIXTURE_HOME").unwrap()).canonicalize().unwrap();
        for var in ["HOME","XDG_CONFIG_HOME","XDG_STATE_HOME","XDG_DATA_HOME","XDG_CACHE_HOME"] {
            assert!(PathBuf::from(std::env::var_os(var).unwrap()).canonicalize().unwrap().starts_with(&home));
        }
        let mut cfg=crate::config::Settings::default();cfg.accent="#7588ef".into();cfg.lang="ru".into();
        let mut clock=Widget::new(21,"wallclock");clock.style="monoblock".into();clock.color="wall".into();
        let mut player=Widget::new(22,"media");player.look="card".into();player.frame=true;player.label=true;player.pixel_art=true;
        cfg.widgets=vec![clock.clone(),player.clone()];let mut st=State::new(cfg,crate::wm::Wm::default());
        let mut fonts=crate::font::Fonts::with("sans-serif");let mut icons=crate::icons::Icons::new("");
        for lang in ["ru","en"] {
            crate::i18n::set(lang);
            for (file,w,page,plate) in [
                ("clock",&clock,Page::Look,false),("faces",&clock,Page::Faces(false),false),
                ("analog",&clock,Page::Faces(true),false),("color",&clock,Page::Ink("color"),false),
                ("place",&clock,Page::Place,false),("player",&player,Page::Look,true),
                ("art",&player,Page::Cover,false),("playerstyle",&player,Page::Choice("look_media"),false)
            ] {
                let mut m=crate::menu::MenuState::new("synthetic",0,0,"",crate::widgets::widget_menu(w));
                m.widget=Some(w.id);m.panel=Some(w.clone());m.nav=Nav{page,plate_open:plate,..Nav::default()};
                let (ww,hh)=crate::menu::size(&m,&mut fonts);let hh=hh+4;st.menu=Some(m);
                let mut buffer=vec![0u32;(ww*hh)as usize];
                let mut ui=Ui{cv:crate::gfx::Canvas::new(&mut buffer,ww,hh),f:&mut fonts,ic:&mut icons,t:st.t,
                   zones:vec![],ptr:None,down:false,anim:false,blink:false,tr:crate::i18n::tr};
                assert!(crate::menu::draw(&mut ui,&st,ww,hh).is_some());
                let bounds=R::new(0,0,ww,hh);assert!(ui.zones.iter().all(|z|z.r==z.r.inter(&bounds)));
                // Тот же поиск сверху вниз, которым pointer input захватывает действие при нажатии.
                let hit=|x:i32,y:i32| ui.zones.iter().rev().find(|z|z.r.contains(x as f64,y as f64)).map(|z|&z.act);
                assert_eq!(hit(ww-62,21),Some(&Act::EditBarDrag),"шапку можно тащить на любой странице");
                assert!(matches!(hit(ww-20,21),Some(Act::WSet(_,"close",""))));
                if matches!(page,Page::Look|Page::Place|Page::Faces(_)) {assert!(!matches!(hit(PAD+40,57),Some(Act::EditBarDrag)));}
                let has=|key:&str,val:&str|ui.zones.iter().any(|z|matches!(z.act,Act::WSet(_,k,v) if k==key&&v==val));
                match file{
                    "clock"=>{assert!(has("_panel","faces"));assert!(has("_panel","color"));assert!(!has("style","monoblock"));}
                    "faces"=>{for &face in DIGITAL{assert!(has("style",face));}}
                    "analog"=>{for &face in ANALOG{assert!(has("style",face));}}
                    "color"=>{for &(key,_) in COLORS{assert!(has("color",key));}assert!(has("hex_focus","")&&has("hex_apply","")&&has("color","wall"));}
                    "place"=>{assert!(has("layer","clock")&&has("auto","")&&has("contrast",""));assert!(ui.zones.iter().any(|z|matches!(z.act,Act::GridSizeMenu(_))));}
                    "player"=>{assert!(PLATES.iter().all(|p|has("plate",p.0)));
                        for cmd in ["look_media","disc","progress","color","plate","plate_shape","plate_shadow","plate_tone"]{assert!(has("_panel",cmd),"{cmd}");}assert!(has("frame","")&&has("label",""));}
                    "art"=>assert!(has("disc","big")&&has("pixel_art","")),
                    "playerstyle"=>{for &(kind,_) in crate::widgets::MEDIA_LOOKS{assert!(has("look",kind));}}
                    _=>{}
                }
                drop(ui);
                if lang=="ru"&&std::env::var_os("HIKARI_PANEL_WRITE_PNG").is_some(){
                    let img=image::RgbImage::from_fn(ww as u32,hh as u32,|x,y|{
                        let p=buffer[(y*ww as u32+x)as usize];image::Rgb([(p>>16)as u8,(p>>8)as u8,p as u8])
                    });img.save(home.join(format!("{file}.png"))).unwrap();
                }
            }
        }
    }
}
