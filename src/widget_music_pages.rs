//! Визуальное состояние двух страниц компактного плеера, отдельно для каждого ID.
use crate::app::{App, SKind, State};
use crate::config::{Settings, Widget};
use crate::media::MediaState;
use crate::ui::Act;
use std::cell::RefCell;
use std::collections::HashMap;
use std::time::{Duration, Instant};

const SLIDE: f32 = 0.180;
const FEEDBACK: Duration = Duration::from_millis(420);
const DOTS_FOR: Duration = Duration::from_secs(3);
const WHEEL_GAP: Duration = Duration::from_millis(190);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MusicFeedback {
    Play,
    Pause,
}

impl MusicFeedback {
    fn command(self) -> &'static str {
        match self {
            Self::Play => "play",
            Self::Pause => "pause",
        }
    }
}

fn toggle(m: &MediaState) -> Option<MusicFeedback> {
    m.can_widget(&Act::MediaPlay).then_some(if m.playing() {
        MusicFeedback::Pause
    } else {
        MusicFeedback::Play
    })
}

pub struct Snapshot {
    pub page: u8,
    pub from: u8,
    /// Уже сглаженный визуальный прогресс: рисовать напрямую.
    pub progress: f32,
    pub dots_visible: bool,
    pub feedback: Option<MusicFeedback>,
    pub feedback_opacity: f32,
    pub marquee_elapsed: Option<f32>,
}

impl Snapshot {
    fn settled(page: u8) -> Self {
        Self {
            page,
            from: page,
            progress: 1.0,
            dots_visible: false,
            feedback: None,
            feedback_opacity: 0.0,
            marquee_elapsed: None,
        }
    }
}

#[derive(Clone, Copy)]
struct Slide {
    started: Instant,
    position: f32,
    secs: f32,
}

impl Slide {
    fn at(self, target: u8, now: Instant) -> (f32, bool) {
        let t = (now.saturating_duration_since(self.started).as_secs_f32() / self.secs)
            .clamp(0.0, 1.0);
        let k = 1.0 - (1.0 - t).powi(3);
        (self.position + (f32::from(target) - self.position) * k, t >= 1.0)
    }
}

struct Overlay {
    action: MusicFeedback,
    player: String,
    started: Instant,
}

struct Marquee {
    player: String,
    title: String,
    artist: String,
    started: Instant,
}

impl Marquee {
    fn for_media(m: &MediaState, now: Instant) -> Self {
        Self { player: m.inst.clone(), title: m.title.clone(), artist: m.artist.clone(), started: now }
    }

    fn matches(&self, m: &MediaState) -> bool {
        self.player == m.inst && self.title == m.title && self.artist == m.artist
    }
}

#[derive(Default)]
struct Page {
    target: u8,
    slide: Option<Slide>,
    dots_until: Option<Instant>,
    feedback: Option<Overlay>,
    marquee: Option<Marquee>,
}

impl Page {
    fn position(&self, now: Instant) -> (f32, bool) {
        self.slide.map_or((f32::from(self.target), true), |a| a.at(self.target, now))
    }
}

#[derive(Clone, Copy)]
struct Scroll {
    sid: u32,
    id: u32,
    sum: f64,
    threshold: f64,
    continuous: bool,
    fired: bool,
    last: Instant,
}

#[derive(Default)]
pub struct MusicPages {
    pages: RefCell<HashMap<u32, Page>>,
    scroll: Option<Scroll>,
}

fn tempo(s: &Settings) -> f32 {
    if s.anim_speed.is_finite() { s.anim_speed.clamp(0.1, 4.) } else { 1. }
}

pub(crate) fn swipe_page(dx: f64, dy: f64) -> Option<u8> {
    (dx.is_finite() && dy.is_finite() && dy.abs() >= 22.0 && dy.abs() > dx.abs() * 1.2)
        .then_some(u8::from(dy < 0.0))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MusicRelease {
    Ignore,
    Click,
    Page(u8),
}

/// По фону и обеим обложкам можно листать жестом. Точки реагируют только на щелчок.
pub(crate) fn pointer_release(
    act: &Act, same_left: bool, moved: bool, dx: f64, dy: f64,
) -> MusicRelease {
    if !same_left || !dx.is_finite() || !dy.is_finite() {
        return MusicRelease::Ignore;
    }
    if matches!(act, Act::WidgetMusicScroll(_) | Act::WidgetMusicToggle(..)) {
        if let Some(page) = swipe_page(dx, dy) {
            return MusicRelease::Page(page);
        }
    }
    if matches!(act, Act::WidgetMusicPage(..) | Act::WidgetMusicToggle(..))
        && !moved && dx.abs() + dy.abs() <= 5.0
    {
        MusicRelease::Click
    } else {
        MusicRelease::Ignore
    }
}

pub(crate) fn is_dot(w: &Widget) -> bool {
    w.on && w.kind == "media" && crate::widgets::media_look(w) == "dot"
}

impl MusicPages {
    /// Не будим неподвижную обложку каждую секунду при воспроизведении.
    pub(crate) fn progress_each_second(&self, id: u32, media: &MediaState) -> bool {
        media.playing() && media.length.is_finite() && media.length > 0.0
            && self.pages.borrow().get(&id).is_some_and(|p| p.target == 1)
    }

    pub fn snapshot(&self, id: u32, s: &Settings, m: &MediaState) -> Snapshot {
        self.snapshot_at(id, s, m, Instant::now())
    }

    fn snapshot_at(&self, id: u32, s: &Settings, m: &MediaState, now: Instant) -> Snapshot {
        let mut pages = self.pages.borrow_mut();
        let Some(p) = pages.get_mut(&id) else { return Snapshot::settled(0) };
        let mut a = Snapshot::settled(p.target);
        a.dots_visible = p.dots_until.is_some_and(|until| now < until);
        if !s.anim() {
            p.slide = None;
            p.marquee = None;
        }
        let (position, done) = p.position(now);
        if done {
            p.slide = None;
        } else {
            a.from = 1 - a.page;
            a.progress = if a.page == 1 { position } else { 1.0 - position };
            a.progress = a.progress.clamp(0.0, 1.0);
        }
        if p.feedback.as_ref().is_some_and(|f| f.player != m.inst
            || now.saturating_duration_since(f.started) >= FEEDBACK) {
            p.feedback = None;
        }
        if let Some(f) = &p.feedback {
            a.feedback = Some(f.action);
            a.feedback_opacity = if s.anim() {
                let elapsed = now.saturating_duration_since(f.started).as_secs_f32();
                (1.0 - ((elapsed - 0.10) / 0.32).max(0.0)).clamp(0., 1.)
            } else { 1.0 };
        }
        if s.anim() && a.page == 1 && done {
            if p.marquee.as_ref().is_none_or(|t| !t.matches(m)) {
                p.marquee = Some(Marquee::for_media(m, now));
            }
            a.marquee_elapsed = p.marquee.as_ref().map(|t|
                now.saturating_duration_since(t.started).as_secs_f32() / tempo(s));
        } else if s.anim() && a.from == 1 && !done {
            // У уходящей страницы текст замирает на текущей позиции.
            a.marquee_elapsed = p.marquee.as_ref().filter(|t| t.matches(m)).zip(p.slide)
                .map(|(t, slide)| slide.started.saturating_duration_since(t.started).as_secs_f32() / tempo(s));
        } else if done {
            p.marquee = None;
        }
        if a.page == 0 && done && p.feedback.is_none() && p.dots_until.is_none() {
            pages.remove(&id);
        }
        a
    }

    fn set(&mut self, id: u32, page: u8, s: &Settings, now: Instant) -> bool {
        if page > 1 || self.pages.get_mut().get(&id).map_or(0, |p| p.target) == page {
            return false;
        }
        let p = self.pages.get_mut().entry(id).or_default();
        let position = if s.anim() { p.position(now).0 } else { f32::from(page) };
        let distance = (f32::from(page) - position).abs();
        p.target = page;
        p.dots_until = Some(now + DOTS_FOR);
        p.slide = (s.anim() && distance > 0.001).then_some(Slide {
            started: now,
            position,
            secs: SLIDE * tempo(s) * distance.max(0.35),
        });
        if page == 1 {
            p.marquee = None;
        }
        p.feedback = None;
        true
    }

    pub(crate) fn dots_visible(&self, id: u32, now: Instant) -> bool {
        self.pages.borrow().get(&id).and_then(|p| p.dots_until)
            .is_some_and(|until| now < until)
    }

    fn expire_dots(&mut self, id: u32, until: Instant) -> bool {
        let pages = self.pages.get_mut();
        let Some(p) = pages.get_mut(&id) else { return false };
        if p.dots_until != Some(until) {
            return false; // старый таймер: после перелистывания срок уже новый
        }
        p.dots_until = None;
        if p.target == 0 && p.position(until).1 && p.feedback.is_none() {
            pages.remove(&id);
        }
        true
    }

    fn give_feedback(&mut self,id:u32, action:MusicFeedback, player:&str, now:Instant) -> bool {
        let p=self.pages.get_mut().entry(id).or_default();
        // Быстрые повторы одной и той же команды до ответа плеера не плодят процессы.
        if p.feedback.as_ref().is_some_and(|f| f.player == player && f.action==action
            && now.saturating_duration_since(f.started) < Duration::from_millis(170)) {
            return false;
        }
        p.feedback=Some(Overlay { action, player:player.to_owned(), started:now });
        true
    }

    fn feedback_expires(&mut self,id:u32, stamp:Instant) -> bool {
        let Some(p)=self.pages.get_mut().get_mut(&id) else { return false };
        if p.feedback.as_ref().is_none_or(|f|f.started!=stamp) {
            return false;
        }
        p.feedback=None;
        true
    }

    fn retain(&mut self, mut visible:impl FnMut(u32)->bool) {
        self.pages.get_mut().retain(|id,_|visible(*id));
        if self.scroll.is_some_and(|a|!visible(a.id)) {
            self.scroll=None;
        }
    }

    pub(crate) fn clear_scroll(&mut self, sid: u32) {
        if self.scroll.is_some_and(|a| a.sid == sid) {
            self.scroll = None;
        }
    }

    pub(crate) fn axis(&mut self, key:(u32,u32), delta:f64, threshold:f64, continuous:bool,
        stop:bool, now:Instant) -> Option<u8> {
        let (sid,id)=key;
        if !delta.is_finite() || delta == 0.0 {
            if stop { self.clear_scroll(sid); }
            return None;
        }
        let mut a=self.scroll.filter(|a|a.sid==sid && a.id==id && a.threshold==threshold
            && a.continuous==continuous && now.saturating_duration_since(a.last) < WHEEL_GAP)
            .unwrap_or(Scroll { sid,id,sum:0.0,threshold,continuous,fired:false,last:now });
        a.last=now;
        if a.sum.signum()!=delta.signum() {
            a.sum=0.0;
        }
        a.sum += delta.clamp(-2.0*threshold,2.0*threshold);
        let hit = (!a.fired && a.sum.abs() >= threshold).then_some(u8::from(a.sum>0.0));
        if hit.is_some() {
            a.sum=0.0;
            a.fired=continuous;
        }
        self.scroll=(!stop).then_some(a);
        hit
    }
}

impl State {
    pub(crate) fn music_pages_sync(&mut self) {
        let frames=&self.widget_frames;
        let s=&self.set;
        self.widget_music_pages.retain(|id| frames.contains_key(&id)
            && s.widgets.iter().any(|w|w.id==id && is_dot(w)));
    }
}

impl App {
    pub(crate) fn dot_surface(&self,sid:u32,id:u32) -> bool {
        !self.st.editing && !self.st.locked && self.st.set.widgets_shown
            && self.surfs.get(&sid).is_some_and(|s|!s.closing && s.kind==SKind::Widget(id)
                && self.st.widget_frames.get(&id).is_some_and(|(o,_)|o==&s.output))
            && self.st.set.widgets.iter().any(|w|w.id==id && is_dot(w))
    }

    pub(crate) fn widget_music_page(&mut self,sid:u32,id:u32,page:u8) {
        let now = Instant::now();
        if !self.dot_surface(sid, id)
            || !self.st.widget_music_pages.set(id, page, &self.st.set, now)
        {
            return;
        }
        self.mark(sid);
        // Старый таймер не перерисует плеер, если срок продлила следующая страница.
        let until = now + DOTS_FOR;
        let _ = self.handle.insert_source(calloop::timer::Timer::from_deadline(until),
            move |_, _, app: &mut App| {
                if app.st.widget_music_pages.expire_dots(id, until) {
                    app.dirty(&SKind::Widget(id));
                }
                calloop::timer::TimeoutAction::Drop
            });
    }

    pub(crate) fn widget_music_toggle(&mut self,sid:u32,id:u32,page:u8) {
        if !self.dot_surface(sid,id) {
            return;
        }
        let now=Instant::now();
        let snapshot=self.st.widget_music_pages.snapshot_at(id,&self.st.set,&self.st.media,now);
        // Нажатие принадлежит конкретной странице: запоздалый кадр/слайд
        // не должен отправить команду, даже если на другой странице тоже есть обложка.
        if snapshot.page != page || snapshot.from != page || snapshot.progress < 1.0 {
            return;
        }
        let Some(action)=toggle(&self.st.media) else { return };
        let player=&self.st.media.inst;
        if !self.st.widget_music_pages.give_feedback(id,action,player,now) {
            return;
        }
        self.media_ctl(action.command());
        self.mark(sid);
        // Одно снятие оверлея и при запрещённых анимациях. Ни одного быстрого
        // фонового тика для статичного плеера без движения текста.
        let _=self.handle.insert_source(calloop::timer::Timer::from_duration(FEEDBACK),
            move |_,_,app:&mut App| {
                if app.st.widget_music_pages.feedback_expires(id,now) {
                    app.dirty(&SKind::Widget(id));
                }
                calloop::timer::TimeoutAction::Drop
            });
    }

    pub(crate) fn widget_music_axis(&mut self,sid:u32,id:u32, delta:f64, threshold:f64,
        continuous:bool,stop:bool) {
        if !self.dot_surface(sid,id) || self.press.is_some() {
            self.st.widget_music_pages.clear_scroll(sid);
            return;
        }
        if let Some(page)=self.st.widget_music_pages.axis((sid,id),delta,threshold,continuous,stop,Instant::now()) {
            self.widget_music_page(sid,id,page);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media::WidgetControls;

    fn settings(animated: bool) -> Settings {
        Settings { animations:animated, anim_speed:1.0, ..Default::default() }
    }

    fn media() -> MediaState {
        MediaState {
            inst:"demo".into(), status:"Playing".into(), length:110.0,
            title:"A potentially long track".into(), artist:"A long artist".into(),
            widget_controls:WidgetControls { control:true,play:true,pause:true,..Default::default() },
            ..Default::default()
        }
    }

    #[test]
    fn stable_cover_needs_no_frame_without_interaction_and_ids_do_not_share_pages() {
        let when=Instant::now();
        let s=settings(true);
        let m=media();
        let mut book=MusicPages::default();
        for id in [5,9,36] {
            let frame=book.snapshot_at(id,&s,&m,when);
            assert_eq!((frame.page,frame.from,frame.progress),(0,0,1.0));
            assert!(frame.feedback.is_none() && frame.marquee_elapsed.is_none());
            assert!(!book.progress_each_second(id,&m));
        }
        assert!(book.pages.get_mut().is_empty());
        assert!(!book.set(5,0,&s,when));
        assert!(!book.set(5,2,&s,when));
        assert!(book.set(5,1,&s,when));
        assert!(!book.set(5,1,&s,when+Duration::from_millis(12)));
        let frame=book.snapshot_at(5,&s,&m,when+Duration::from_millis(40));
        assert_eq!((frame.page,frame.from),(1,0));
        assert!(frame.progress>0.0 && frame.progress<1.0 && frame.marquee_elapsed.is_none());
        assert!(book.progress_each_second(5,&m));
        assert!(!book.progress_each_second(9,&m));
        assert_eq!(book.snapshot_at(9,&s,&m,when).page,0);
        book.retain(|id| id==9);
        assert!(book.pages.get_mut().is_empty());
    }

    #[test]
    fn reversing_mid_slide_starts_at_the_same_visual_location() {
        let s=settings(true);
        let m=media();
        let mut b=MusicPages::default();
        let start=Instant::now();
        b.set(2,1,&s,start);
        let now=start+Duration::from_millis(45);
        let before=b.snapshot_at(2,&s,&m,now);
        assert!(b.set(2,0,&s,now));
        let reversed=b.snapshot_at(2,&s,&m,now);
        assert_eq!((reversed.page,reversed.from),(0,1));
        assert!((before.progress + reversed.progress - 1.0).abs()<0.0001);
        let end=b.snapshot_at(2,&s,&m,now+Duration::from_millis(200));
        assert_eq!((end.page,end.from,end.progress),(0,0,1.0));
        assert!(end.dots_visible);
        assert!(b.expire_dots(2, now + DOTS_FOR));
        assert!(b.pages.get_mut().is_empty());
    }

    #[test]
    fn reduce_motion_snaps_and_marquee_restarts_from_new_metadata() {
        let now=Instant::now();
        let s=settings(false);
        let mut b=MusicPages::default();
        let mut m=media();
        assert!(b.set(2,1,&s,now));
        let still=b.snapshot_at(2,&s,&m,now);
        assert_eq!((still.page,still.from,still.progress),(1,1,1.0));
        assert!(still.marquee_elapsed.is_none());
        let s=settings(true);
        assert_eq!(b.snapshot_at(2,&s,&m,now).marquee_elapsed,Some(0.0));
        assert!(b.snapshot_at(2,&s,&m,now+Duration::from_secs(2)).marquee_elapsed.unwrap()>1.0);
        m.artist="New artist".into();
        assert_eq!(b.snapshot_at(2,&s,&m,now+Duration::from_secs(2)).marquee_elapsed,Some(0.0));
    }

    #[test]
    fn dots_follow_successful_turns_only_and_expire_once_per_widget() {
        let t = Instant::now();
        let s = settings(false);
        let m = media();
        let mut b = MusicPages::default();
        for id in [2, 5] {
            assert!(!b.snapshot_at(id, &s, &m, t).dots_visible);
        }
        assert!(b.give_feedback(2, MusicFeedback::Pause, "demo", t));
        assert!(!b.snapshot_at(2, &s, &m, t).dots_visible);
        assert!(!b.set(2, 0, &s, t));
        assert!(!b.set(2, 2, &s, t));
        assert!(!b.dots_visible(2, t));

        assert!(b.set(2, 1, &s, t));
        assert!(b.snapshot_at(2, &s, &m, t).dots_visible);
        assert!(!b.dots_visible(5, t));
        let next = t + Duration::from_secs(1);
        assert!(!b.set(2, 1, &s, next));
        assert!(b.set(5, 1, &s, next));
        let back = t + Duration::from_secs(2);
        assert!(b.set(2, 0, &s, back));
        assert!(!b.expire_dots(2, t + DOTS_FOR)); // устаревший таймер не гасит точки
        assert!(b.snapshot_at(2, &s, &m, t + DOTS_FOR).dots_visible);

        assert!(!b.snapshot_at(5, &s, &m, next + DOTS_FOR).dots_visible);
        assert!(b.expire_dots(5, next + DOTS_FOR));
        assert!(!b.expire_dots(5, next + DOTS_FOR));
        assert!(b.dots_visible(2, next + DOTS_FOR));
        assert_eq!(b.snapshot_at(5, &s, &m, next + DOTS_FOR).page, 1);
        assert!(!b.dots_visible(2, back + DOTS_FOR));
        assert!(b.expire_dots(2, back + DOTS_FOR));
        assert!(!b.pages.get_mut().contains_key(&2));
    }

    #[test]
    fn axes_require_intent_and_latch_trackpad_until_lift() {
        let now=Instant::now();
        let mut b=MusicPages::default();
        assert_eq!(b.axis((13,2),8.0,24.0,true,false,now),None);
        assert_eq!(b.axis((13,2),8.0,24.0,true,false,now),None);
        assert_eq!(b.axis((13,2),8.0,24.0,true,false,now),Some(1));
        assert_eq!(b.axis((13,2),-40.0,24.0,true,false,now),None);
        assert_eq!(b.axis((13,2),0.0,24.0,true,true,now),None);
        assert_eq!(b.axis((13,2),-30.0,24.0,true,false,now),Some(0));
        let next=now+Duration::from_millis(250);
        assert_eq!(b.axis((13,2),-40.0,120.0,false,false,next),None);
        assert_eq!(b.axis((13,2),-80.0,120.0,false,false,next),Some(0));
        assert_eq!(b.axis((13,2),120.0,120.0,false,false,next),Some(1));
        assert_eq!(swipe_page(1.,-28.),Some(1));
        assert_eq!(swipe_page(1., 28.),Some(0));
        assert_eq!(swipe_page(32.,25.),None);
        assert_eq!(swipe_page(4.,15.),None);
    }

    #[test]
    fn both_covers_separate_release_from_swipe_and_other_controls() {
        use MusicRelease::*;
        let cover = Act::WidgetMusicToggle(2, 0);
        let small = Act::WidgetMusicToggle(2, 1);
        let dot = Act::WidgetMusicPage(2, 1);
        let blank = Act::WidgetMusicScroll(2);
        let progress = Act::MediaSeek;
        assert_eq!(pointer_release(&cover, true, false, 1.0, 0.0), Click);
        assert_eq!(pointer_release(&cover, true, true, 1.0, -31.0), Page(1));
        assert_eq!(pointer_release(&cover, true, true, 33.0, -4.0), Ignore);
        assert_eq!(pointer_release(&cover, true, true, 0.0, 0.0), Ignore);
        assert_eq!(pointer_release(&cover, false, false, 0.0, 0.0), Ignore);
        assert_eq!(pointer_release(&small, true, false, 0.0, 0.0), Click);
        assert_eq!(pointer_release(&small, true, true, 0.0, 31.0), Page(0));
        assert_eq!(pointer_release(&small, true, true, 0.0, -31.0), Page(1));
        assert_eq!(pointer_release(&small, true, true, 29.0, 8.0), Ignore);
        assert_eq!(pointer_release(&small, true, true, 0.0, 0.0), Ignore);
        assert_eq!(pointer_release(&dot, true, true, 0.0, -31.0), Ignore);
        assert_eq!(pointer_release(&blank, true, true, 0.0, 31.0), Page(0));
        assert_eq!(pointer_release(&progress, true, false, 0.0, 0.0), Ignore);
    }

    #[test]
    fn explicit_feedback_fades_once_and_play_capabilities_are_respected() {
        let now=Instant::now();
        let mut m=media();
        let s=settings(true);
        let mut b=MusicPages::default();
        assert_eq!(toggle(&m),Some(MusicFeedback::Pause));
        m.widget_controls.pause=false;
        assert_eq!(toggle(&m),None);
        m.status="Paused".into();
        assert_eq!(toggle(&m),Some(MusicFeedback::Play));
        m.widget_controls.control=false;
        assert_eq!(toggle(&m),None);
        assert!(b.give_feedback(2, MusicFeedback::Play,"demo",now));
        assert!(!b.give_feedback(2, MusicFeedback::Play,"demo",now+Duration::from_millis(50)));
        let fades=b.snapshot_at(2,&s,&m,now+Duration::from_millis(250));
        assert_eq!(fades.feedback,Some(MusicFeedback::Play));
        assert!(fades.feedback_opacity>0.0 && fades.feedback_opacity<1.0);
        assert_eq!(b.snapshot_at(2,&settings(false),&m,now+Duration::from_millis(250)).feedback_opacity,1.0);
        assert!(b.snapshot_at(2,&s,&m,now+FEEDBACK).feedback.is_none());
        assert!(!b.feedback_expires(2,now));
    }
}
