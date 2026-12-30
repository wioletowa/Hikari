// Плагины: папки в ~/.config/hikari/plugins/<имя>/ с plugin.toml и любой программой. Шелл
// запускает её и говорит с ней строками JSON: ей в stdin — события, от неё из stdout — что
// показать. Папку смотрим раз в 2 с: положили — плагин запущен, убрали — остановлен, поправили
// plugin.toml или программу — перезапущен. Упавший перезапускается, трижды за минуту — бросаем
// и показываем его последнюю строку stderr во вкладке «плагины». Шелл от плагина не зависит:
// пишем ему из своей нити, читаем из своей, ждать его никто не ждёт.
//
// plugin.toml:
//   name = "Погода"            name_en = "Weather"
//   description = "…"          description_en = "…"
//   exec = "main.py"           # от папки плагина; не исполняемый — через python3 / sh / node
//   events = ["track", "notify", "workspace"]
//   [[bar]]      id = "temp"   name = "температура"      # модуль бара plugin:<папка>:<id>
//   [[widget]]   id = "card"   name = "карточка"         # виджет стола
//   [launcher]   prefix = "w " name = "погода"          # пусто — получает каждый запрос
//   [[shot_tool]]   id, name, icon, drag = "rect" | "line" | "point"   # инструмент скриншотилки
//   [[shot_action]] id, name, icon                                     # кнопка: готовый снимок
//   [[param]]    key = "city"  name = "город"  type = "text" | "bool" | "choice"
//                default = "Moscow"  choices = ["a", "b"]
//
// Плагин → шелл (строка — один объект):
//   {"bar":"temp","text":"−3°","icon":"snow","color":"accent|dim|warn|ok|#rrggbb"}
//   {"widget":"card","title":"…","lines":["…"],"value":0.4}
//   {"results":"запрос","items":[{"title":"…","sub":"…","copy":"…"|"open":"url"|"exec":["…"]|"id":"…"}]}
//   {"notify":{"title":"…","body":"…"}}      {"copy":"текст в буфер"}
//   {"shot":7,"draw":[…],"image":"файл.png"}  или {"shot":7,"error":"…"}   # ответ на "shot"
// Шелл → плагин:
//   {"event":"start","lang":"ru","params":{…}}      {"event":"params","params":{…}}
//   {"event":"click","bar":"temp","button":"left|right|middle"}   {"event":"scroll","bar":"temp","dir":"up|down"}
//   {"event":"click","widget":"card","button":"left"}
//   {"event":"query","text":"…"}      {"event":"pick","id":"…"}
//   {"event":"track","title":"…","artist":"…","status":"Playing"}
//   {"event":"notify","app":"…","summary":"…","body":"…"}
//   {"event":"workspace","idx":2,"name":"…"}
//   {"event":"shot","shot":7,"tool":"…","image":"…png","w":…,"h":…,"from":[x,y],"to":[x,y],"color":"#…","size":4,"scale":1.0}
//   {"event":"shot_action","action":"…","image":"…png","w":…,"h":…}

use crate::app::{App, Msg, SKind, State};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

/// падений за минуту, после которых плагин больше не поднимаем сами
const MAX_FAILS: usize = 3;
const SCAN: Duration = Duration::from_secs(2);
/// строка длиннее — не протокол, а мусор: пропускаем, чтобы не копить её в памяти
const LINE_MAX: usize = 1 << 20;
/// событий плагину в очереди: не читает stdin — лишние теряются, а не копятся
const QUEUE: usize = 512;
/// строк плагина, ждущих главную нить: дальше его stdout читаем не быстрее, чем шелл успевает
const INFLIGHT: usize = 256;

pub type Tx = mpsc::SyncSender<String>;

#[derive(Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Part {
    pub id: String,
    pub name: String,
    pub name_en: String,
    // Метаданные сетки необязательны: ошибочное объявление не ломает сам плагин.
    pub allowed_spans: Option<toml::Value>,
    pub default_span: Option<toml::Value>,
    /// щелчок по модулю бара открывает его окошко
    pub popup: bool,
    /// значок плитки
    pub icon: String,
    /// какие файлы берёт действие кармана: image, video, audio, «*» или расширения
    pub types: Vec<String>,
}

#[derive(Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Launch {
    pub prefix: String,
    pub name: String,
}

impl Part {
    pub(crate) fn widget_spans(&self) -> Option<crate::widget_layout::SpanSpec> {
        let pair = |v:&toml::Value| -> Option<[u8;2]> {
            let a=v.as_array()?;
            if a.len()!=2 { return None; }
            Some([u8::try_from(a[0].as_integer()?).ok()?, u8::try_from(a[1].as_integer()?).ok()?])
        };
        let a=self.allowed_spans.as_ref()?.as_array()?;
        if a.is_empty() || a.len()>24 { return None; }
        let a:Vec<_>=a.iter().filter_map(pair).filter(|p|(1..=4).contains(&p[0])&&(1..=3).contains(&p[1])).collect();
        if a.is_empty() { return None; }
        let d=self.default_span.as_ref().and_then(pair);
        Some(crate::widget_layout::SpanSpec::plugin(&a,d))
    }
}

#[derive(Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Param {
    pub key: String,
    pub name: String,
    pub name_en: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub default: Option<toml::Value>,
    pub choices: Vec<String>,
}

/// инструмент или кнопка для скриншотилки (snapplug.rs)
#[derive(Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct ShotPart {
    pub id: String,
    pub name: String,
    pub name_en: String,
    pub icon: String,
    /// чем метят: rect (по умолчанию), line, point
    pub drag: String,
    /// показывать ли в ряду параметров цвета и толщину (по умолчанию да)
    pub color: Option<bool>,
    pub size: Option<bool>,
}

#[derive(Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Manifest {
    pub name: String,
    pub name_en: String,
    pub description: String,
    pub description_en: String,
    pub exec: String,
    pub events: Vec<String>,
    pub bar: Vec<Part>,
    pub widget: Vec<Part>,
    /// плитки панели управления
    pub tile: Vec<Part>,
    /// действия с файлом в кармане
    pub file_action: Vec<Part>,
    pub launcher: Option<Launch>,
    pub shot_tool: Vec<ShotPart>,
    pub shot_action: Vec<ShotPart>,
    pub param: Vec<Param>,
    /// чего просит: ключ plugbox::PERMS → зачем (строка) или true
    pub permissions: HashMap<String, toml::Value>,
}

/// часть без подписи — под своим id
pub fn or_id<'a>(name: &'a str, id: &'a str) -> &'a str {
    if name.is_empty() {
        id
    } else {
        name
    }
}

/// подпись на языке шелла: английской нет — русская
pub fn lang<'a>(ru: &'a str, en: &'a str) -> &'a str {
    if crate::i18n::en() && !en.is_empty() {
        en
    } else {
        ru
    }
}

impl Manifest {
    /// просит ли разрешение и зачем
    pub fn asks(&self, perm: &str) -> Option<&str> {
        match self.permissions.get(perm)? {
            toml::Value::String(s) => Some(s),
            toml::Value::Boolean(true) => Some(""),
            _ => None,
        }
    }
    pub fn title<'a>(&'a self, id: &'a str) -> &'a str {
        let n = lang(&self.name, &self.name_en);
        if n.is_empty() {
            id
        } else {
            n
        }
    }
}

/// что плагин показал в бар или на виджет
#[derive(Clone, Debug, Default)]
pub struct Out {
    pub text: String,
    pub icon: String,
    pub color: String,
    pub title: String,
    pub lines: Vec<String>,
    pub value: Option<f32>,
    /// свои элементы вместо строк (plugui.rs)
    pub ui: Vec<crate::plugui::El>,
    /// плитка горит
    pub on: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    Off,
    Running,
    /// упал слишком часто: последняя строка stderr
    Crashed(String),
    /// plugin.toml не читается
    Bad(String),
}

struct Proc {
    child: Child,
    tx: Tx,
    err: Arc<Mutex<String>>,
    /// сколько его строк ещё не разобрано; Arc исчез — плагин остановлен
    load: Arc<AtomicUsize>,
}

pub struct Plugin {
    pub id: String,
    pub dir: PathBuf,
    pub man: Manifest,
    pub status: Status,
    pub bars: HashMap<String, Out>,
    pub widgets: HashMap<String, Out>,
    pub popups: HashMap<String, Out>,
    pub tiles: HashMap<String, Out>,
    sig: Vec<(PathBuf, Option<SystemTime>, u64)>,
    proc: Option<Proc>,
    gen: u64,
    fails: Vec<Instant>,
    /// с какими разрешениями запущен
    grants: Vec<String>,
}

/// общее с поставщиком лаунчера (он живёт в Engine, а ответы приходят в главную нить)
#[derive(Default)]
pub struct Shared {
    /// папка → (префикс, куда писать)
    pub senders: HashMap<String, (String, Tx)>,
    /// папка → (запрос, на который ответ, строки)
    pub results: HashMap<String, (String, Vec<hikari_launch::Item>)>,
    /// папка → последний отправленный запрос
    pub asked: HashMap<String, String>,
}

impl Shared {
    /// строка id — ответ плагина, чьим непустым префиксом начинается запрос
    pub fn addressed(&self, query: &str, id: &str) -> bool {
        split(id)
            .and_then(|(pid, _)| self.senders.get(pid))
            .is_some_and(|(pre, _)| !pre.is_empty() && query.starts_with(pre.as_str()))
    }
}

/// файл, который сейчас делает плагин
pub struct Job {
    pub id: u32,
    pub pid: String,
    pub src: PathBuf,
    /// папка со ссылкой на него
    dir: PathBuf,
}

#[derive(Default)]
pub struct Hub {
    pub list: Vec<Plugin>,
    pub shared: Arc<Mutex<Shared>>,
    scanned: Option<Instant>,
    gen: u64,
    track: String,
    ws: Option<u64>,
    /// снимки, отданные плагинам: папка (0700), файлы и когда их стереть
    pub(crate) shots: Option<PathBuf>,
    pub(crate) files: Vec<(PathBuf, Instant)>,
    pub(crate) req: u32,
    quiet: bool,
    /// чьи настройки раскрыты во вкладке
    pub(crate) opened: Option<String>,
    /// чьё окошко открыто у бара: плагин и модуль
    pub(crate) popup: Option<(String, String)>,
    /// файлы из кармана в работе
    pub(crate) jobs: Vec<Job>,
    /// картинки плагинов: когда изменён файл и он сам
    pub(crate) imgs: HashMap<PathBuf, (Option<SystemTime>, Option<std::rc::Rc<crate::gfx::Img>>)>,
}

impl Drop for Hub {
    fn drop(&mut self) {
        // перезапуск шелла — exec: PDEATHSIG не сработает, и плагины остались бы сиротами
        for p in &self.list {
            if let Some(pr) = &p.proc {
                unsafe {
                    libc::kill(-(pr.child.id() as i32), libc::SIGTERM);
                }
            }
        }
        if let Some(d) = &self.shots {
            let _ = std::fs::remove_dir_all(d);
        }
    }
}

pub fn dir() -> PathBuf {
    hikari_px::paths::config_dir().join("hikari/plugins")
}

fn sig_of(dir: &Path, exec: &str) -> Vec<(PathBuf, Option<SystemTime>, u64)> {
    let mut v = vec![];
    for p in [dir.join("plugin.toml"), dir.join(exec)] {
        let m = std::fs::metadata(&p).ok();
        v.push((
            p,
            m.as_ref().and_then(|m| m.modified().ok()),
            m.map(|m| m.len()).unwrap_or(0),
        ));
    }
    v
}

fn read_manifest(dir: &Path) -> Result<Manifest, String> {
    // «:» разделяет имя плагина и его части в настройках
    if dir.file_name().is_some_and(|n| n.to_string_lossy().contains(':')) {
        return Err(crate::tf!("в имени папки не должно быть «:»", "the folder name must not contain “:”").to_string());
    }
    let s = std::fs::read_to_string(dir.join("plugin.toml")).map_err(|e| e.to_string())?;
    let m: Manifest = toml::from_str(&s).map_err(|e| e.message().to_string())?;
    if m.exec.trim().is_empty() {
        return Err(crate::tf!("нет exec", "no exec").to_string());
    }
    if m.exec.contains("..") || m.exec.starts_with('/') {
        return Err(crate::tf!("exec — только внутри папки плагина", "exec must stay inside the plugin folder").to_string());
    }
    Ok(m)
}

/// значения параметров: сохранённые поверх заданных в plugin.toml
pub fn params(st: &State, p: &Plugin) -> Map<String, Value> {
    let saved = st.set.plugin_params.get(&p.id);
    let mut out = Map::new();
    for prm in &p.man.param {
        let v = saved
            .and_then(|s| s.get(&prm.key).cloned())
            .or_else(|| {
                prm.default
                    .as_ref()
                    .and_then(|d| serde_json::to_value(d).ok())
            })
            .unwrap_or(match prm.kind.as_str() {
                "bool" => Value::Bool(false),
                "choice" => Value::String(prm.choices.first().cloned().unwrap_or_default()),
                _ => Value::String(String::new()),
            });
        out.insert(prm.key.clone(), v);
    }
    out
}

/// чем запускать: исполняемый файл — сам, иначе по расширению
fn command(dir: &Path, exec: &str) -> Vec<std::ffi::OsString> {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join(exec);
    let runnable = std::fs::metadata(&path)
        .map(|m| m.permissions().mode() & 0o111 != 0)
        .unwrap_or(false);
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    match (runnable, ext) {
        (true, _) => vec![path.into()],
        (false, "py") => vec!["python3".into(), "-u".into(), path.into()],
        (false, "js") => vec!["node".into(), path.into()],
        _ => vec!["sh".into(), path.into()],
    }
}

/// разрешения, которые и просит плагин, и дал пользователь
pub fn granted(st: &State, p: &Plugin) -> Vec<String> {
    let mine = st.set.plugin_grants.get(&p.id);
    let has = |k: &str| p.man.asks(k).is_some() && mine.is_some_and(|m| m.iter().any(|x| x == k));
    crate::plugbox::PERMS.iter().filter(|x| has(x.0)).map(|x| x.0.to_string()).collect()
}

/// просит то, чего ещё не дали
pub fn wants(st: &State, p: &Plugin) -> bool {
    let have = granted(st, p);
    crate::plugbox::PERMS.iter().any(|x| p.man.asks(x.0).is_some() && !have.iter().any(|h| h == x.0))
}

/// stdout и stderr плагина построчно: длинное пропускаем, испорченный UTF-8 не обрывает чтение
fn read_lines(r: impl Read, id: &str, mut f: impl FnMut(String) -> bool) {
    let mut r = BufReader::new(r);
    let mut buf = vec![];
    let mut long = false;
    loop {
        buf.clear();
        match (&mut r).take(LINE_MAX as u64).read_until(b'\n', &mut buf) {
            Ok(0) | Err(_) => return,
            Ok(_) => {}
        }
        let whole = buf.last() == Some(&b'\n') || buf.len() < LINE_MAX;
        if !whole {
            if !long {
                hikari_px::logln!("plugin {id}: line is too long, skipped");
            }
            long = true;
            continue;
        }
        // хвост длинной строки — тоже она
        if std::mem::take(&mut long) {
            continue;
        }
        if !f(String::from_utf8_lossy(&buf).trim_end().to_string()) {
            return;
        }
    }
}

/// процесс завершился, но ещё не прибран: номер группы пока наш, и сигнал уйдёт только ей
fn exited(pid: i32) -> bool {
    unsafe {
        let mut i: libc::siginfo_t = std::mem::zeroed();
        let flags = libc::WEXITED | libc::WNOHANG | libc::WNOWAIT;
        libc::waitid(libc::P_PID, pid as libc::id_t, &mut i, flags) != 0 || i.si_pid() != 0
    }
}

/// EOF уже отправлен: 2 с на выход, потом SIGTERM и SIGKILL всей группе (скрипт мог завести детей)
fn reap(mut child: Child) {
    let pid = child.id() as i32;
    let wait = |ms: u64| {
        let t = Instant::now();
        while !exited(pid) {
            if t.elapsed() >= Duration::from_millis(ms) {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    wait(2000);
    unsafe {
        libc::kill(-pid, libc::SIGTERM);
    }
    wait(1000);
    std::thread::sleep(Duration::from_millis(200));
    unsafe {
        libc::kill(-pid, libc::SIGKILL);
    }
    let _ = child.wait();
}

/// текст плагина одной строкой не длиннее n знаков
pub(crate) fn clip(s: String, n: usize) -> String {
    if s.len() <= n && !s.contains(char::is_control) {
        return s;
    }
    s.chars().take(n).map(|c| if c.is_control() { ' ' } else { c }).collect()
}

pub(crate) fn color_of(t: &crate::theme::Theme, c: &str) -> crate::gfx::C {
    match c {
        "accent" => t.red,
        "dim" => t.text_dim,
        "warn" => t.warn,
        "ok" => t.ok,
        "red" | "bad" => crate::gfx::C::hex(0xe05555),
        s if s.starts_with('#') && s.len() == 7 => u32::from_str_radix(&s[1..], 16)
            .map(crate::gfx::C::hex)
            .unwrap_or(t.text),
        _ => t.text,
    }
}


impl Plugin {
    pub(crate) fn send(&self, v: Value) {
        if let Some(p) = &self.proc {
            let _ = p.tx.try_send(v.to_string());
        }
    }
    pub(crate) fn tx(&self) -> Option<Tx> {
        self.proc.as_ref().map(|p| p.tx.clone())
    }
    pub fn running(&self) -> bool {
        self.proc.is_some()
    }
    fn stop(&mut self) {
        if let Some(Proc { child, tx, .. }) = self.proc.take() {
            // очередь закрыта — нить записи закроет stdin
            drop(tx);
            std::thread::spawn(move || reap(child));
        }
        self.bars.clear();
        self.widgets.clear();
        self.popups.clear();
        self.tiles.clear();
    }
}

impl App {
    /// раз в тик: папка (раз в 2 с), события для подписанных
    pub fn plug_tick(&mut self) {
        let due = self.st.plug.scanned.is_none_or(|t| t.elapsed() >= SCAN);
        if due {
            self.st.plug.scanned = Some(Instant::now());
            self.plug_scan();
        }
        self.plug_events();
        self.plug_popup_tick();
        // выключили посреди работы с файлом — карман не должен ждать вечно
        let lost: Vec<String> = self.st.plug.jobs.iter().filter(|j| !self.plug_by(&j.pid).is_some_and(|p| p.running())).map(|j| j.pid.clone()).collect();
        for pid in lost {
            self.plug_files_lost(&pid);
        }
        self.plug_shots_clean();
    }

    fn plug_scan(&mut self) {
        let root = dir();
        write_guide(&root);
        let mut found: Vec<(String, PathBuf)> = std::fs::read_dir(&root)
            .map(|rd| {
                rd.flatten()
                    .filter(|e| e.path().join("plugin.toml").is_file())
                    .filter_map(|e| Some((e.file_name().into_string().ok()?, e.path())))
                    .collect()
            })
            .unwrap_or_default();
        found.sort();
        let mut changed = false;
        // ушедшие
        let before = self.st.plug.list.len();
        for p in self.st.plug.list.iter_mut() {
            if !found.iter().any(|f| f.0 == p.id) {
                p.stop();
            }
        }
        self.st
            .plug
            .list
            .retain(|p| found.iter().any(|f| f.0 == p.id));
        changed |= before != self.st.plug.list.len();
        // плагин удалили: другому с тем же именем его разрешения не достанутся
        let gone = self.st.set.plugin_grants.len();
        self.st.set.plugin_grants.retain(|id, _| found.iter().any(|f| f.0 == *id));
        if gone != self.st.set.plugin_grants.len() {
            self.settings_changed();
        }
        for (id, path) in found {
            let off = self.st.set.plugins_off.contains(&id);
            let i = match self.st.plug.list.iter().position(|p| p.id == id) {
                Some(i) => i,
                None => {
                    self.st.plug.list.push(Plugin {
                        id: id.clone(),
                        dir: path.clone(),
                        man: Manifest::default(),
                        status: Status::Off,
                        bars: HashMap::new(),
                        widgets: HashMap::new(),
                        popups: HashMap::new(),
                        tiles: HashMap::new(),
                        sig: vec![],
                        proc: None,
                        gen: 0,
                        fails: vec![],
                        grants: vec![],
                    });
                    self.st.plug.list.len() - 1
                }
            };
            let exec = self.st.plug.list[i].man.exec.clone();
            let mut sig = sig_of(&path, &exec);
            let edited = sig != self.st.plug.list[i].sig;
            if edited {
                // plugin.toml сменился — exec мог тоже
                let p = &mut self.st.plug.list[i];
                p.stop();
                p.fails.clear();
                match read_manifest(&path) {
                    Ok(m) => {
                        sig = sig_of(&path, &m.exec);
                        p.man = m;
                        p.status = Status::Off;
                    }
                    Err(e) => {
                        p.man = Manifest::default();
                        p.status = Status::Bad(e);
                    }
                }
                p.sig = sig;
                changed = true;
            }
            let p = &self.st.plug.list[i];
            if matches!(p.status, Status::Bad(_) | Status::Crashed(_)) {
                continue;
            }
            if off && p.running() {
                let p = &mut self.st.plug.list[i];
                p.stop();
                p.status = Status::Off;
                changed = true;
            } else if !off && p.running() && p.grants != granted(&self.st, p) {
                // разрешения сменились: они действуют только с запуска
                self.st.plug.list[i].stop();
                self.plug_start(i);
                changed = true;
            } else if !off && !p.running() {
                self.plug_start(i);
                changed = true;
            }
        }
        if changed {
            self.plug_sync_shared();
            if self.st.set.widgets.iter().any(|w| w.kind=="plugin") {self.sync_widgets();}
            self.dirty_where(|k| {
                matches!(k, SKind::Bar | SKind::Widget(_) | SKind::Modal)
            });
            self.dirty_panels();
        }
    }

    fn plug_start(&mut self, i: usize) {
        self.st.plug.gen += 1;
        let gen = self.st.plug.gen;
        let prm = params(&self.st, &self.st.plug.list[i]);
        let tx_main = self.tx.clone();
        let grants = granted(&self.st, &self.st.plug.list[i]);
        let share = self.plug_share(&self.st.plug.list[i].id.clone());
        let p = &mut self.st.plug.list[i];
        if !crate::plugbox::available() {
            p.status = Status::Crashed(crate::tf!("нужен пакет bubblewrap: без него плагины не запускаются", "install bubblewrap: plugins do not run without it"));
            return;
        }
        let data = crate::plugbox::data_of(&p.id);
        let inbox = crate::plugbox::inbox_of(&p.id);
        // от прошлого запуска
        let _ = std::fs::remove_dir_all(&inbox);
        let dirs = std::fs::create_dir_all(&data).and_then(|_| std::fs::create_dir_all(&inbox)).map_err(|e| e.to_string());
        let ready = share.ok_or_else(|| "XDG_RUNTIME_DIR".to_string()).and_then(|s| dirs.map(|_| s));
        let share = match ready {
            Ok(s) => s,
            Err(e) => {
                p.status = Status::Crashed(e);
                return;
            }
        };
        p.grants = grants.clone();
        let cage = crate::plugbox::Cage { dir: &p.dir, data: &data, share: &share, inbox: &inbox, home: hikari_px::paths::home(), grants: &grants };
        let mut cmd = cage.command(&command(&p.dir, &p.man.exec));
        {
            use std::os::unix::process::CommandExt;
            cmd.process_group(0);
            // шелл умер — плагин следом (а не висит сиротой)
            unsafe {
                cmd.pre_exec(|| {
                    libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
                    Ok(())
                });
            }
        }
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                p.status = Status::Crashed(e.to_string());
                return;
            }
        };
        let (Some(stdin), Some(stdout), Some(stderr)) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take())
        else {
            let _ = child.kill();
            return;
        };
        let (tx, rx) = mpsc::sync_channel::<String>(QUEUE);
        std::thread::spawn(move || {
            let mut w = stdin;
            for line in rx {
                if w.write_all(line.as_bytes()).is_err()
                    || w.write_all(b"\n").is_err()
                    || w.flush().is_err()
                {
                    break;
                }
            }
        });
        let id = p.id.clone();
        let load = Arc::new(AtomicUsize::new(0));
        let weak = Arc::downgrade(&load);
        std::thread::spawn(move || {
            read_lines(stdout, &id, |line| {
                while let Some(l) = weak.upgrade() {
                    if l.load(Ordering::Acquire) < INFLIGHT {
                        l.fetch_add(1, Ordering::AcqRel);
                        return tx_main.send(Msg::Plug(id.clone(), gen, Some(line))).is_ok();
                    }
                    drop(l);
                    std::thread::sleep(Duration::from_millis(5));
                }
                // остановлен: дочитываем молча, чтобы он не застрял на записи
                true
            });
            // последняя строка stderr объясняет падение: дать её дочитать
            std::thread::sleep(Duration::from_millis(60));
            let _ = tx_main.send(Msg::Plug(id.clone(), gen, None));
        });
        let err = Arc::new(Mutex::new(String::new()));
        {
            let err = err.clone();
            let id = p.id.clone();
            std::thread::spawn(move || {
                read_lines(stderr, &id, |line| {
                    hikari_px::logln!("plugin {id}: {line}");
                    if !line.trim().is_empty() {
                        if let Ok(mut e) = err.lock() {
                            *e = clip(line, 200);
                        }
                    }
                    true
                });
            });
        }
        p.proc = Some(Proc { child, tx, err, load });
        // новенькому — нынешние трек и стол, остальные их уже знают
        let now: Vec<Value> = [("track", Some(track_ev(&self.st))), ("workspace", ws_ev(&self.st))]
            .into_iter()
            .filter(|(k, _)| self.st.plug.list[i].man.events.iter().any(|e| e == k))
            .filter_map(|(_, v)| v)
            .collect();
        if let Ok(mut sh) = self.st.plug.shared.lock() {
            let id = &self.st.plug.list[i].id;
            sh.asked.remove(id);
            sh.results.remove(id);
        }
        let p = &mut self.st.plug.list[i];
        p.gen = gen;
        p.status = Status::Running;
        p.send(json!({
            "event": "start",
            "lang": if crate::i18n::en() { "en" } else { "ru" },
            "params": prm,
            "data": data,
            "granted": grants,
        }));
        for v in now {
            p.send(v);
        }
    }

    /// папка обмена с плагином: своя у каждого, 0700
    pub(crate) fn plug_share(&mut self, id: &str) -> Option<PathBuf> {
        use std::os::unix::fs::DirBuilderExt;
        let hub = &mut self.st.plug;
        if hub.shots.as_ref().is_none_or(|d| !d.is_dir()) {
            hub.shots = hikari_px::paths::private_tmp("hikari-plugins").ok();
        }
        let d = hub.shots.as_ref()?.join(id);
        std::fs::DirBuilder::new().mode(0o700).recursive(true).create(&d).ok()?;
        Some(d)
    }

    /// лаунчер открыт заново: прошлые ответы устарели, спросить ещё раз
    pub fn plug_query_reset(&mut self) {
        if let Ok(mut sh) = self.st.plug.shared.lock() {
            sh.asked.clear();
            sh.results.clear();
        }
    }

    /// лаунчеру — кому слать запросы
    fn plug_sync_shared(&mut self) {
        let Ok(mut sh) = self.st.plug.shared.lock() else {
            return;
        };
        sh.senders.clear();
        for p in &self.st.plug.list {
            if let (Some(l), Some(pr)) = (&p.man.launcher, &p.proc) {
                sh.senders
                    .insert(p.id.clone(), (l.prefix.clone(), pr.tx.clone()));
            }
        }
        let ids: Vec<String> = sh.senders.keys().cloned().collect();
        sh.results.retain(|k, _| ids.contains(k));
        sh.asked.retain(|k, _| ids.contains(k));
    }

    /// строка от плагина (None — его stdout закрылся: вышел или упал)
    pub fn plug_msg(&mut self, id: String, gen: u64, line: Option<String>) {
        let Some(i) = self.st.plug.list.iter().position(|p| p.id == id && p.gen == gen) else {
            return;
        };
        let Some(line) = line else {
            let p = &mut self.st.plug.list[i];
            if !p.running() {
                return;
            }
            let err = p
                .proc
                .as_ref()
                .and_then(|pr| pr.err.lock().ok().map(|e| e.clone()))
                .unwrap_or_default();
            p.stop();
            self.plug_files_lost(&id);
            let p = &mut self.st.plug.list[i];
            let now = Instant::now();
            p.fails.retain(|t| now.duration_since(*t) < Duration::from_secs(60));
            p.fails.push(now);
            p.status = if p.fails.len() >= MAX_FAILS {
                Status::Crashed(if err.is_empty() {
                    crate::tf!("вышел", "exited").to_string()
                } else {
                    err
                })
            } else {
                // поднимет следующий обход папки
                Status::Off
            };
            self.plug_sync_shared();
            self.dirty_where(|k| matches!(k, SKind::Bar | SKind::Widget(_)));
            self.dirty_panels();
            return;
        };
        // остановлен, но строка успела встать в очередь
        let Some(pr) = &self.st.plug.list[i].proc else { return };
        pr.load.fetch_sub(1, Ordering::AcqRel);
        if line.trim().is_empty() {
            return;
        }
        let Ok(v) = serde_json::from_str::<Value>(&line) else {
            hikari_px::logln!("plugin {id}: not JSON ({} bytes)", line.len());
            return;
        };
        let s = |k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
        if let Some(b) = v.get("bar").and_then(|x| x.as_str()) {
            let o = Out {
                text: clip(s("text"), 80),
                icon: s("icon"),
                color: s("color"),
                ..Default::default()
            };
            self.st.plug.list[i].bars.insert(b.to_string(), o);
            self.dirty(&SKind::Bar);
        }
        let list = v.get("ui").map(|u| self.plug_ui_parse(i, u)).unwrap_or_default();
        if let Some(b) = v.get("popup").and_then(|x| x.as_str()) {
            let o = Out { title: clip(s("title"), 80), text: clip(s("text"), 120), ui: list.clone(), ..Default::default() };
            self.st.plug.list[i].popups.insert(b.to_string(), o);
            if self.st.plug.popup.as_ref().is_some_and(|p| p.0 == id && p.1 == b) {
                self.resize_popup();
                self.dirty(&SKind::Popup);
            }
        }
        if let Some(k) = v.get("tile").and_then(|x| x.as_str()) {
            let o = Out {
                text: clip(s("text"), 60),
                icon: s("icon"),
                on: v.get("on").and_then(|x| x.as_bool()).unwrap_or(false),
                ..Default::default()
            };
            self.st.plug.list[i].tiles.insert(k.to_string(), o);
            self.dirty(&SKind::Popup);
        }
        if let Some(w) = v.get("widget").and_then(|x| x.as_str()) {
            let o = Out {
                ui: list,
                title: clip(s("title"), 200),
                text: clip(s("text"), 200),
                color: s("color"),
                lines: v
                    .get("lines")
                    .and_then(|x| x.as_array())
                    .map(|a| {
                        a.iter()
                            .filter_map(|l| l.as_str().map(|l| clip(l.into(), 300)))
                            .take(12)
                            .collect()
                    })
                    .unwrap_or_default(),
                value: v.get("value").and_then(|x| x.as_f64()).map(|f| f as f32),
                ..Default::default()
            };
            self.st.plug.list[i].widgets.insert(w.to_string(), o);
            self.dirty_where(|k| matches!(k, SKind::Widget(_)));
        }
        if let Some(q) = v.get("results").and_then(|x| x.as_str()) {
            let apps = self.st.plug.list[i].grants.iter().any(|g| g == "apps");
            let items = v
                .get("items")
                .and_then(|x| x.as_array())
                .map(|a| a.iter().take(30).filter_map(|it| launch_item(&id, it, apps)).collect())
                .unwrap_or_default();
            if let Ok(mut sh) = self.st.plug.shared.lock() {
                sh.results.insert(id.clone(), (q.to_string(), items));
            }
            self.launcher_woke();
        }
        if let Some(n) = v.get("notify") {
            let g = |k: &str| n.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
            // самим плагинам не пересылаем: подписанный на «notify» отвечал бы сам себе без конца
            self.st.plug.quiet = true;
            self.toast_note(&g("title"), &g("body"));
            self.st.plug.quiet = false;
        }
        if let Some(c) = v.get("copy").and_then(|x| x.as_str()) {
            let c = c.to_string();
            std::thread::spawn(move || crate::snap::copy_text(&c));
        }
        if let Some(n) = v.get("file").and_then(|x| x.as_u64()) {
            self.plug_file_reply(i, n as u32, &v);
        }
        if v.get("shot").is_some() {
            self.snap_plug_reply(&id, &v);
        }
    }

    /// элементы интерфейса от плагина; картинки — только из его папок
    fn plug_ui_parse(&mut self, i: usize, v: &Value) -> Vec<crate::plugui::El> {
        let id = self.st.plug.list[i].id.clone();
        let share = self.plug_share(&id);
        let (dir, data) = (self.st.plug.list[i].dir.clone(), crate::plugbox::data_of(&id));
        let roots: Vec<&Path> = [Some(dir.as_path()), Some(data.as_path()), share.as_deref()].into_iter().flatten().collect();
        let list = crate::plugui::parse(v, &|name| crate::plugbox::own_file(&roots, name));
        self.plug_ui_images(&list);
        list
    }

    // ── файлы из кармана ────────────────────────────────────────────────────

    /// отдать файл действию плагина («plugin:папка:id»); false — плагин не работает
    pub fn plug_file_start(&mut self, job: u32, src: &Path, action: &str) -> bool {
        let Some((pid, aid)) = split(action) else { return false };
        let Some(tx) = self.plug_by(pid).and_then(|p| p.tx()) else { return false };
        let dir = crate::plugbox::inbox_of(pid).join(job.to_string());
        self.st.plug.jobs.push(Job { id: job, pid: pid.into(), src: src.into(), dir: dir.clone() });
        let (src, aid, main) = (src.to_path_buf(), aid.to_string(), self.tx.clone());
        std::thread::spawn(move || {
            let name = src.file_name().unwrap_or_default().to_os_string();
            let to = dir.join(&name);
            // ссылка; другой диск — копия
            let put = std::fs::create_dir_all(&dir).and_then(|_| std::fs::hard_link(&src, &to).or_else(|_| std::fs::copy(&src, &to).map(|_| ())));
            let sent = put.map_err(|e| e.to_string()).and_then(|_| {
                let ev = json!({"event": "file", "action": aid, "file": job, "path": to, "name": name.to_string_lossy()});
                tx.try_send(ev.to_string()).map_err(|_| crate::i18n::tr("плагин не отвечает").to_string())
            });
            if let Err(e) = sent {
                let _ = main.send(Msg::Shelf(crate::shelf::ShelfMsg::Done(job, Err(e))));
            }
        });
        true
    }

    fn plug_file_take(&mut self, job: u32) -> Option<Job> {
        let i = self.st.plug.jobs.iter().position(|j| j.id == job)?;
        let j = self.st.plug.jobs.remove(i);
        let _ = std::fs::remove_dir_all(&j.dir);
        Some(j)
    }

    /// «отмена» в кармане
    pub fn plug_file_cancel(&mut self, job: u32) {
        if let Some(j) = self.plug_file_take(job) {
            if let Some(p) = self.plug_by(&j.pid) {
                p.send(json!({"event": "file_cancel", "file": job}));
            }
        }
    }

    /// плагин вышел или упал посреди работы
    fn plug_files_lost(&mut self, pid: &str) {
        let lost: Vec<u32> = self.st.plug.jobs.iter().filter(|j| j.pid == pid).map(|j| j.id).collect();
        for id in lost {
            self.plug_file_take(id);
            self.shelf_msg(crate::shelf::ShelfMsg::Done(id, Err(crate::i18n::tr("плагин закрылся").into())));
        }
    }

    /// {"file":N, "progress":0.4 | "done":"имя" | "done":true | "error":"…"}
    fn plug_file_reply(&mut self, i: usize, job: u32, v: &Value) {
        use crate::shelf::ShelfMsg;
        let p = &self.st.plug.list[i];
        let (pid, dir) = (p.id.clone(), p.dir.clone());
        // чужую работу плагин не закончит
        if !self.st.plug.jobs.iter().any(|j| j.id == job && j.pid == pid) {
            return;
        }
        if let Some(k) = v["progress"].as_f64() {
            return self.shelf_msg(ShelfMsg::Prog(job, k.clamp(0.0, 1.0) as f32));
        }
        if let Some(e) = v["error"].as_str() {
            self.plug_file_take(job);
            return self.shelf_msg(ShelfMsg::Done(job, Err(clip(e.into(), 160))));
        }
        if v["done"].as_bool() == Some(true) {
            self.plug_file_take(job);
            return self.shelf_msg(ShelfMsg::Quiet(job));
        }
        let Some(name) = v["done"].as_str() else { return };
        let (data, share) = (crate::plugbox::data_of(&pid), self.plug_share(&pid));
        let roots: Vec<&Path> = [Some(dir.as_path()), Some(data.as_path()), share.as_deref()].into_iter().flatten().collect();
        let made = crate::plugbox::own_file(&roots, name);
        let Some(j) = self.plug_file_take(job) else { return };
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let r = made.ok_or_else(|| crate::i18n::tr("плагин не оставил файла").to_string()).and_then(|m| crate::shelf::adopt(&j.src, &m));
            let _ = tx.send(Msg::Shelf(ShelfMsg::Done(job, r)));
        });
    }

    /// есть ли у модуля бара окошко
    pub fn plug_popup_of(&self, m: &str) -> Option<(String, String)> {
        let (pid, mid) = split(m)?;
        let p = self.plug_by(pid).filter(|p| p.running())?;
        p.man.bar.iter().any(|b| b.id == mid && b.popup).then(|| (pid.to_string(), mid.to_string()))
    }

    /// окошко модуля: открыть или закрыть, а если открыто чужое — сменить
    pub fn plug_popup_open(&mut self, who: (String, String), out: &str, at: (i32, i32)) {
        if self.st.popup_is("plug") && self.st.plug.popup.as_ref() != Some(&who) {
            self.close_popup_now();
            self.plug_popup_tick();
        }
        if !self.st.popup_is("plug") {
            self.st.plug.popup = Some(who.clone());
            if let Some(p) = self.plug_by(&who.0) {
                p.send(json!({"event": "popup", "popup": who.1, "open": true}));
            }
        }
        self.open_popup("plug", out, at);
        self.plug_popup_tick();
    }

    /// окошко закрыли — сказать плагину: обновлять его больше незачем
    pub fn plug_popup_tick(&mut self) {
        if self.st.plug.popup.is_none() || self.st.popup_is("plug") {
            return;
        }
        if let Some((pid, mid)) = self.st.plug.popup.take() {
            if self.st.field_focus == Some("plugin_ui") {
                (self.st.field_focus, self.st.plug_edit) = (None, None);
            }
            if let Some(p) = self.plug_by(&pid) {
                p.send(json!({"event": "popup", "popup": mid, "open": false}));
            }
        }
    }

    /// события подписанным: трек, стол (уведомления — plug_notify из on_notif)
    fn plug_events(&mut self) {
        let m = &self.st.media;
        let track = format!("{}\u{1}{}\u{1}{}", m.title, m.artist, m.status);
        if track != self.st.plug.track {
            self.st.plug.track = track;
            self.plug_broadcast("track", track_ev(&self.st));
        }
        let ws = self.st.wm.ws.iter().find(|w| w.focused);
        let wid = ws.map(|w| w.id);
        if wid != self.st.plug.ws {
            self.st.plug.ws = wid;
            if let Some(ev) = ws_ev(&self.st) {
                self.plug_broadcast("workspace", ev);
            }
        }
    }

    pub fn plug_notify(&mut self, app: &str, summary: &str, body: &str) {
        if self.st.plug.quiet {
            return;
        }
        self.plug_broadcast(
            "notify",
            json!({"event": "notify", "app": app, "summary": summary, "body": body}),
        );
    }

    fn plug_broadcast(&self, kind: &str, ev: Value) {
        for p in &self.st.plug.list {
            if p.man.events.iter().any(|e| e == kind) {
                p.send(ev.clone());
            }
        }
    }

    fn plug_by(&self, id: &str) -> Option<&Plugin> {
        self.st.plug.list.iter().find(|p| p.id == id)
    }

    /// щелчки и колесо по своему: модули бара, виджеты, вкладка; true — съедено
    pub fn plug_click(&mut self, a: &crate::ui::Act, button: u32) -> bool {
        use crate::ui::Act;
        let btn = match button {
            0x111 => "right",
            0x112 => "middle",
            _ => "left",
        };
        match a {
            Act::PlugBar(m) => {
                if let Some((pid, mid)) = split(m) {
                    if let Some(p) = self.plug_by(pid) {
                        p.send(json!({"event": "click", "bar": mid, "button": btn}));
                    }
                }
            }
            Act::PlugWidget(src) => {
                if let Some((pid, wid)) = src.split_once(':') {
                    if let Some(p) = self.plug_by(pid) {
                        p.send(json!({"event": "click", "widget": wid, "button": btn}));
                    }
                }
            }
            Act::PlugToggle(pid) => {
                let off = &mut self.st.set.plugins_off;
                if let Some(i) = off.iter().position(|x| x == pid) {
                    off.remove(i);
                    // упавший — снова в строй по щелчку
                    if let Some(p) = self.st.plug.list.iter_mut().find(|p| &p.id == pid) {
                        if matches!(p.status, Status::Crashed(_)) {
                            p.status = Status::Off;
                            p.fails.clear();
                        }
                    }
                } else {
                    off.push(pid.clone());
                }
                self.settings_changed();
                self.st.plug.scanned = None;
                self.plug_scan();
            }
            Act::PlugUi(who, id, v) => {
                if button == 0x110 {
                    self.plug_ui_press(who, id, v);
                }
                return true;
            }
            // ползунок уже разобран, пока его вели
            Act::PlugSlide(..) => return true,
            Act::PlugInput(who, id) => {
                self.plug_ui_edit(who, id);
                return true;
            }
            Act::PlugTile(k) => {
                if let Some((pid, tid)) = tile_split(k) {
                    if let Some(p) = self.plug_by(pid) {
                        p.send(json!({"event": "tile", "tile": tid, "button": btn}));
                    }
                }
                return true;
            }
            Act::PlugGrant(pid, perm) => {
                let g = self.st.set.plugin_grants.entry(pid.clone()).or_default();
                match g.iter().position(|x| x == perm) {
                    Some(i) => {
                        g.remove(i);
                    }
                    None => g.push(perm.to_string()),
                }
                self.settings_changed();
                self.plug_scan();
            }
            Act::PlugOpen(pid) => {
                let o = &mut self.st.plug.opened;
                *o = if o.as_ref() == Some(pid) { None } else { Some(pid.clone()) };
            }
            Act::PlugPlace(m, at) => {
                let s = &mut self.st.set;
                for l in [&mut s.bar_left, &mut s.bar_center, &mut s.bar_right] {
                    l.retain(|x| x != m);
                }
                match at {
                    1 => s.bar_left.push(m.clone()),
                    2 => s.bar_center.push(m.clone()),
                    3 => s.bar_right.insert(0, m.clone()),
                    _ => {}
                }
                self.settings_changed();
            }
            Act::PlugRetry(pid) => {
                if let Some(p) = self.st.plug.list.iter_mut().find(|p| &p.id == pid) {
                    p.status = Status::Off;
                    p.fails.clear();
                    p.sig.clear();
                }
                self.plug_scan();
            }
            Act::PlugBarPlace(m) => {
                let s = &mut self.st.set;
                let at = if s.bar_left.contains(m) {
                    1
                } else if s.bar_center.contains(m) {
                    2
                } else if s.bar_right.contains(m) {
                    3
                } else {
                    0
                };
                s.bar_left.retain(|x| x != m);
                s.bar_center.retain(|x| x != m);
                s.bar_right.retain(|x| x != m);
                match (at + 1) % 4 {
                    1 => s.bar_left.push(m.clone()),
                    2 => s.bar_center.push(m.clone()),
                    3 => s.bar_right.insert(0, m.clone()),
                    _ => {}
                }
                self.settings_changed();
            }
            Act::PlugWidgetAdd(src) => {
                let s = &mut self.st.set;
                let id = s.next_widget_id();
                let mut w = crate::config::Widget::new(id, "plugin");
                w.source = src.clone();
                s.widgets.push(w);
                self.settings_changed();
            }
            Act::PlugParam(pid, key) => {
                let Some(p) = self.plug_by(pid) else { return true };
                let Some(prm) = p.man.param.iter().find(|x| &x.key == key).cloned() else {
                    return true;
                };
                let cur = params(&self.st, p).get(key).cloned().unwrap_or(Value::Null);
                let v = match prm.kind.as_str() {
                    "bool" => Value::Bool(!cur.as_bool().unwrap_or(false)),
                    "choice" if !prm.choices.is_empty() => {
                        let c = cur.as_str().unwrap_or("");
                        let i = prm.choices.iter().position(|x| x == c).map_or(0, |i| i + 1);
                        Value::String(prm.choices[i % prm.choices.len()].clone())
                    }
                    _ => return true,
                };
                self.plug_set_param(pid, key, v);
            }
            Act::PlugField(pid, key) => {
                let cur = self
                    .plug_by(pid)
                    .map(|p| params(&self.st, p))
                    .and_then(|m| m.get(key).and_then(|v| v.as_str().map(String::from)))
                    .unwrap_or_default();
                self.st.plug_field.set(&cur);
                self.st.plug_edit = Some((pid.clone(), key.clone()));
                self.st.field_focus = Some("plugin_param");
            }
            Act::PlugDir => {
                let d = dir();
                let _ = std::fs::create_dir_all(&d);
                let _ = Command::new("xdg-open")
                    .arg(&d)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
                    .map(|mut c| std::thread::spawn(move || c.wait()));
            }
            _ => return false,
        }
        self.dirty_panels();
        true
    }

    /// колесо над модулем бара
    pub fn plug_wheel(&mut self, a: &crate::ui::Act, up: bool) -> bool {
        if let crate::ui::Act::PlugBar(m) = a {
            if let Some((pid, mid)) = split(m) {
                if let Some(p) = self.plug_by(pid) {
                    p.send(json!({"event": "scroll", "bar": mid, "dir": if up { "up" } else { "down" }}));
                }
            }
            return true;
        }
        false
    }

    /// Enter в поле текстового параметра
    pub fn plug_field_apply(&mut self) {
        if let Some((pid, key)) = self.st.plug_edit.take() {
            let v = Value::String(self.st.plug_field.text.clone());
            self.plug_set_param(&pid, &key, v);
        }
        self.st.field_focus = None;
    }

    fn plug_set_param(&mut self, pid: &str, key: &str, v: Value) {
        self.st
            .set
            .plugin_params
            .entry(pid.to_string())
            .or_default()
            .insert(key.to_string(), v);
        self.settings_changed();
        if let Some(p) = self.plug_by(pid) {
            let prm = params(&self.st, p);
            p.send(json!({"event": "params", "params": prm}));
        }
    }

    /// пункт лаунчера с "id": выбор уходит плагину
    pub fn plug_pick(&mut self, pid: &str, id: &str) {
        if let Some(p) = self.plug_by(pid) {
            p.send(json!({"event": "pick", "id": id}));
        }
    }

}

fn track_ev(st: &State) -> Value {
    let m = &st.media;
    json!({"event": "track", "title": m.title, "artist": m.artist, "status": m.status})
}

fn ws_ev(st: &State) -> Option<Value> {
    let w = st.wm.ws.iter().find(|w| w.focused)?;
    Some(json!({"event": "workspace", "idx": w.idx, "name": w.name.clone().unwrap_or_default()}))
}

/// гайд для ИИ-агентов и людей: лежит в папке плагинов, при новой версии — переписывается
const GUIDE: &str = include_str!("../examples/plugins/AGENTS.md");

fn write_guide(root: &Path) {
    let path = root.join("AGENTS.md");
    if std::fs::read_to_string(&path).is_ok_and(|s| s == GUIDE) {
        return;
    }
    let _ = std::fs::create_dir_all(root);
    let _ = std::fs::write(path, GUIDE);
}

/// "plugin:<папка>:<id>" → (папка, id)
pub fn split(m: &str) -> Option<(&str, &str)> {
    m.strip_prefix("plugin:")?.split_once(':')
}

/// ключ плитки плагина в раскладке панели: «plugin/папка/id» (двоеточие там отделяет размер)
pub fn tile_key(pid: &str, id: &str) -> String {
    format!("plugin/{pid}/{id}")
}

pub fn tile_split(k: &str) -> Option<(&str, &str)> {
    k.strip_prefix("plugin/")?.split_once('/')
}

/// плитка работающего плагина: её объявление и что он прислал
pub fn tile_of<'a>(st: &'a State, k: &str) -> Option<(&'a Part, Option<&'a Out>)> {
    let (pid, id) = tile_split(k)?;
    let p = st.plug.list.iter().find(|p| p.id == pid && matches!(p.status, Status::Running))?;
    Some((p.man.tile.iter().find(|t| t.id == id)?, p.tiles.get(id)))
}

/// действия плагинов для этого файла: ключи «plugin:папка:id»
pub fn file_actions(st: &State, kind: &str, ext: &str) -> Vec<&'static str> {
    let fits = |t: &str| t == "*" || t == kind || t.eq_ignore_ascii_case(ext);
    st.plug
        .list
        .iter()
        .filter(|p| matches!(p.status, Status::Running))
        .flat_map(|p| p.man.file_action.iter().filter(|a| a.types.iter().any(|t| fits(t))).map(move |a| (p, a)))
        .map(|(p, a)| crate::snapbar::intern(&format!("plugin:{}:{}", p.id, a.id)))
        .collect()
}

/// подпись действия на маленькой карте
pub fn file_action_name(st: &State, key: &str) -> String {
    let find = || {
        let (pid, id) = split(key)?;
        let a = st.plug.list.iter().find(|p| p.id == pid)?.man.file_action.iter().find(|a| a.id == id)?;
        Some(or_id(lang(&a.name, &a.name_en), &a.id).to_string())
    };
    find().unwrap_or_default()
}

/// метка в argv: такой «запуск» лаунчер отдаёт плагину (launcher.rs)
pub const PICK: &str = "\u{0}plugin";

/// apps — разрешён ли запуск программ: они работают уже вне песочницы
fn launch_item(pid: &str, v: &Value, apps: bool) -> Option<hikari_launch::Item> {
    use hikari_launch::{Action, Icon, Item, Spawn};
    let s = |k: &str| v.get(k).and_then(|x| x.as_str()).map(String::from);
    let title = s("title")?;
    let action = if let Some(c) = s("copy") {
        Action::Copy(c)
    } else if let Some(u) = s("open") {
        // только страницы: file:// и свои схемы запустили бы программу
        if !u.starts_with("https://") && !u.starts_with("http://") {
            return None;
        }
        Action::Open(u)
    } else if let Some(a) = v.get("exec").and_then(|x| x.as_array()) {
        let argv: Vec<String> = a.iter().filter_map(|x| x.as_str().map(String::from)).collect();
        if argv.is_empty() || !apps {
            return None;
        }
        Action::Spawn(Spawn::new(argv))
    } else if let Some(id) = s("id") {
        Action::Spawn(Spawn::new(vec![PICK.into(), pid.into(), id]))
    } else {
        Action::None
    };
    let mut it = Item::new(
        format!("plugin:{pid}:{title}"),
        title,
        s("sub").unwrap_or_default(),
        s("icon").map(Icon::Name).unwrap_or(Icon::Builtin("run")),
        action,
    );
    it.keywords = s("keywords").unwrap_or_default();
    Some(it)
}

/// поставщик лаунчера: запрос — плагинам (по префиксу), ответ — их последние строки на этот запрос
pub struct Provider {
    pub shared: Arc<Mutex<Shared>>,
}

impl hikari_launch::Provider for Provider {
    fn id(&self) -> &'static str {
        "plugins"
    }
    fn answer(&mut self, query: &str) -> Vec<hikari_launch::Item> {
        let Ok(mut sh) = self.shared.lock() else {
            return vec![];
        };
        let mut out = vec![];
        let targets: Vec<(String, String, Tx)> = sh
            .senders
            .iter()
            .map(|(k, (pre, tx))| (k.clone(), pre.clone(), tx.clone()))
            .collect();
        for (pid, pre, tx) in targets {
            let Some(q) = query.strip_prefix(pre.as_str()) else {
                continue;
            };
            if q.trim().is_empty() {
                continue;
            }
            if sh.asked.get(&pid).map(String::as_str) != Some(q) {
                sh.asked.insert(pid.clone(), q.to_string());
                let _ = tx.try_send(json!({"event": "query", "text": q}).to_string());
            }
            if let Some((rq, items)) = sh.results.get(&pid) {
                if rq == q {
                    out.extend(items.iter().cloned());
                }
            }
        }
        out
    }
}

// ── рисование ───────────────────────────────────────────────────────────────

use crate::font::PX;
use crate::gfx::R;
use crate::ui::{Act, Cur, Ui};

/// модуль бара плагина: значок и текст; нет плагина или он молчит — модуля нет
pub fn bar_module(ui: &mut Ui, st: &State, m: &str, x: i32, h: i32, measure: bool) -> i32 {
    let Some((pid, mid)) = split(m) else { return 0 };
    let Some(o) = st
        .plug
        .list
        .iter()
        .find(|p| p.id == pid)
        .and_then(|p| p.bars.get(mid))
    else {
        return 0;
    };
    if o.text.is_empty() && o.icon.is_empty() {
        return 0;
    }
    let t = ui.t;
    let c = color_of(&t, &o.color);
    let iw = if o.icon.is_empty() { 0 } else { 18 };
    let tw = if o.text.is_empty() { 0 } else { ui.f.width(PX, &o.text) };
    let w = 8 + iw + tw + if iw > 0 && tw > 0 { 2 } else { 0 } + 8;
    if measure {
        return w;
    }
    let r = R::new(x, 0, w, h - 1);
    if ui.hover(r) {
        crate::ctlpanel::blob(ui, R::new(x, 3, w, h - 7), 12, t.surface_hi.alpha(1.0));
    }
    let mut cx = x + 8;
    if iw > 0 {
        ui.cv.icon(&o.icon, cx, (h - 1) / 2 - 7, 2, c);
        cx += iw + 2;
    }
    if tw > 0 {
        ui.text_in(PX, R::new(cx, 0, tw + 2, h - 1), &o.text, if iw > 0 { t.text } else { c });
    }
    ui.zone(r, Act::PlugBar(m.to_string()), Cur::Pointer);
    w
}

/// модуль плагина в боковом баре (столбец шириной w с x0): значок и под ним столько знаков текста,
/// сколько влезает; возвращает высоту
pub fn vbar_module(ui: &mut Ui, st: &State, m: &str, x0: i32, w: i32, y: i32, measure: bool) -> i32 {
    let Some((pid, mid)) = split(m) else { return 0 };
    let Some(o) = st
        .plug
        .list
        .iter()
        .find(|p| p.id == pid)
        .and_then(|p| p.bars.get(mid))
    else {
        return 0;
    };
    let icon = !o.icon.is_empty();
    let mut text = String::new();
    for ch in o.text.chars() {
        text.push(ch);
        if ui.f.width(PX, &text) > w - 2 {
            text.pop();
            break;
        }
    }
    let h = if icon { 14 } else { 0 }
        + if text.is_empty() {
            0
        } else if icon {
            16
        } else {
            14
        };
    if h == 0 || measure {
        return h;
    }
    let t = ui.t;
    let c = color_of(&t, &o.color);
    let r = R::new(x0, y - 2, w, h + 4);
    if ui.hover(r) {
        ui.cv.fill(r, t.surface_hi);
    }
    if icon {
        ui.cv.icon(&o.icon, x0 + w / 2 - 7, y, 2, c);
    }
    if !text.is_empty() {
        let ty = y + if icon { 16 } else { 0 };
        ui.text_center(PX, R::new(x0, ty, w, 14), &text, if icon { t.text } else { c });
    }
    ui.zone(r, Act::PlugBar(m.to_string()), Cur::Pointer);
    h
}

/// виджет стола плагина: заголовок, строки, полоска value
pub fn widget(ui: &mut Ui, st: &State, src: &str, r: R, c: crate::gfx::C, framed: bool) {
    let t = ui.t;
    let pad = if framed { 12 } else { 4 };
    let r = R::new(r.x + pad, r.y + pad, r.w - 2 * pad, r.h - 2 * pad);
    let Some((pid, wid)) = src.split_once(':') else { return };
    let p = st.plug.list.iter().find(|p| p.id == pid);
    let o = p.and_then(|p| p.widgets.get(wid));
    let Some(o) = o else {
        let msg = match p {
            None => crate::tf!("плагина {} нет", "plugin {} is gone", pid),
            Some(p) if !p.running() => crate::tf!("{} выключен", "{} is off", p.man.title(pid)),
            Some(p) => crate::tf!("{}: ждём данные", "{}: waiting for data", p.man.title(pid)),
        };
        ui.text_in(PX, R::new(r.x, r.y, r.w, 18), &msg, t.text_faint);
        return;
    };
    if !o.ui.is_empty() {
        ui.zone(r, Act::PlugWidget(src.to_string()), Cur::Pointer);
        return crate::plugui::draw(ui, st, &format!("w:{src}"), r, &o.ui);
    }
    let mut y = r.y;
    if !o.title.is_empty() {
        ui.text_in(PX, R::new(r.x, y, r.w, 18), &o.title, t.text_dim);
        y += 22;
    }
    if !o.text.is_empty() {
        let face = crate::font::px(24);
        ui.text_in(face, R::new(r.x, y, r.w, 30), &o.text, if o.color.is_empty() { c } else { color_of(&t, &o.color) });
        y += 32;
    }
    for l in &o.lines {
        if y + 18 > r.bottom() - if o.value.is_some() { 12 } else { 0 } {
            break;
        }
        ui.text_in(PX, R::new(r.x, y, r.w, 18), l, t.text);
        y += 20;
    }
    if let Some(v) = o.value {
        let b = R::new(r.x, r.bottom() - 6, r.w, 6);
        crate::ctlpanel::blob(ui, b, 3, t.surface_hi.alpha(1.0));
        let w = (b.w as f32 * v.clamp(0.0, 1.0)) as i32;
        if w > 0 {
            crate::ctlpanel::blob(ui, R::new(b.x, b.y, w.max(6), b.h), 3, c);
        }
    }
    ui.zone(r, Act::PlugWidget(src.to_string()), Cur::Pointer);
}


// ── вкладка «плагины» ───────────────────────────────────────────────────────

pub fn tab(ui: &mut Ui, st: &State, b: R) {
    use crate::gfx::BoxStyle;
    use crate::ui::Tone;
    let t = ui.t;
    let mut y = crate::settings::title(ui, b.x, b.y, b.w, "плагины");
    let path = dir().display().to_string().replace(
        &hikari_px::paths::home().display().to_string(),
        "~",
    );
    ui.text_in(
        PX,
        R::new(b.x, y, b.w - 150, 18),
        &crate::tf!("папка: {}  · положил — работает, убрал — выключен", "folder: {}  · drop in — runs, remove — stops", path),
        t.text_dim,
    );
    ui.button(
        R::new(b.right() - 140, y - 3, 140, 24),
        "открыть папку",
        "folder",
        Tone::Ghost,
        false,
        true,
        Act::PlugDir,
    );
    y += 32;
    if st.plug.list.is_empty() {
        ui.text_in(
            PX,
            R::new(b.x, y, b.w, 18),
            "плагинов нет: папка с plugin.toml и программой внутри",
            t.text_faint,
        );
        return;
    }
    for p in &st.plug.list {
        let on = !st.set.plugins_off.contains(&p.id);
        let desc = lang(&p.man.description, &p.man.description_en);
        let half = b.w * 2 / 3;
        ui.toggle(
            R::new(b.x, y, half, 40),
            p.man.title(&p.id),
            if desc.is_empty() { &p.id } else { desc },
            on && matches!(p.status, Status::Running | Status::Off),
            Act::PlugToggle(p.id.clone()),
        );
        let (s, c) = match &p.status {
            Status::Running => (crate::tf!("работает", "running").to_string(), t.ok),
            Status::Off if on => (crate::tf!("запускается…", "starting…").to_string(), t.text_dim),
            Status::Off => (crate::tf!("выключен", "off").to_string(), t.text_faint),
            Status::Crashed(e) => (crate::tf!("упал: {}", "crashed: {}", e), crate::gfx::C::hex(0xe05555)),
            Status::Bad(e) => (crate::tf!("plugin.toml: {}", "plugin.toml: {}", e), crate::gfx::C::hex(0xe05555)),
        };
        let sr = R::new(b.x + half + 10, y, b.w - half - 10, 18);
        ui.text_right(PX, sr, &s, c);
        if matches!(p.status, Status::Crashed(_) | Status::Bad(_)) {
            ui.button(
                R::new(b.right() - 110, y + 20, 110, 22),
                "перезапуск",
                "reboot",
                Tone::Ghost,
                false,
                true,
                Act::PlugRetry(p.id.clone()),
            );
        }
        y += 48;
        if !p.running() && !on {
            ui.cv.fill(R::new(b.x, y - 4, b.w, 1), t.border);
            y += 8;
            continue;
        }
        let col = (b.w - 20) / 2;
        let mut k = 0;
        let place = |y: &mut i32, k: &mut i32| {
            let x = b.x + if *k % 2 == 0 { 0 } else { col + 20 };
            let r = R::new(x, *y, col, 28);
            *k += 1;
            if *k % 2 == 0 {
                *y += 34;
            }
            r
        };
        for part in &p.man.bar {
            let m = format!("plugin:{}:{}", p.id, part.id);
            let s = &st.set;
            let at = if s.bar_left.contains(&m) {
                "слева"
            } else if s.bar_center.contains(&m) {
                "по центру"
            } else if s.bar_right.contains(&m) {
                "справа"
            } else {
                "нет"
            };
            let r = place(&mut y, &mut k);
            crate::settings::opt_btn(
                ui,
                r,
                &crate::tf!("бар: {}", "bar: {}", or_id(lang(&part.name, &part.name_en), &part.id)),
                at,
                Act::PlugBarPlace(m),
            );
        }
        for part in &p.man.widget {
            let r = place(&mut y, &mut k);
            let hov = ui.hover(r);
            ui.cv.pxbox(
                r,
                &BoxStyle::new(
                    if hov { t.surface_hi } else { t.surface },
                    if hov { t.red } else { t.border },
                )
                .bevel(true),
            );
            ui.text_in(
                PX,
                R::new(r.x + 8, r.y, r.w - 16, r.h),
                &crate::tf!("+ на стол: {}", "+ to desktop: {}", or_id(lang(&part.name, &part.name_en), &part.id)),
                t.text,
            );
            ui.zone(r, Act::PlugWidgetAdd(format!("{}:{}", p.id, part.id)), Cur::Pointer);
        }
        if crate::features::SNAP {
            for (part, pre) in p.man.shot_tool.iter().map(|x| (x, "t")).chain(p.man.shot_action.iter().map(|x| (x, "x"))) {
                let id = format!("{pre}:plugin:{}:{}", p.id, part.id);
                let on = crate::snapbar::placed(&st.set, &id);
                let r = place(&mut y, &mut k);
                crate::settings::opt_btn(
                    ui,
                    r,
                    &crate::tf!("скриншот: {}", "screenshot: {}", or_id(lang(&part.name, &part.name_en), &part.id)),
                    if on {
                        crate::i18n::select("в панели", "in the toolbar")
                    } else if pre == "x" {
                        crate::i18n::select("в меню «ещё»", "in the “more” menu")
                    } else {
                        crate::i18n::select("нет", "off")
                    },
                    Act::SnapSlotPlace(crate::snapbar::intern(&id)),
                );
            }
        }
        let vals = params(st, p);
        for prm in &p.man.param {
            let name = lang(&prm.name, &prm.name_en);
            let name = if name.is_empty() { prm.key.as_str() } else { name };
            let v = vals.get(&prm.key).cloned().unwrap_or(Value::Null);
            let r = place(&mut y, &mut k);
            match prm.kind.as_str() {
                "bool" => ui.toggle(
                    R::new(r.x, r.y + 4, r.w, 24),
                    name,
                    "",
                    v.as_bool().unwrap_or(false),
                    Act::PlugParam(p.id.clone(), prm.key.clone()),
                ),
                "choice" => crate::settings::opt_btn(
                    ui,
                    r,
                    name,
                    v.as_str().unwrap_or(""),
                    Act::PlugParam(p.id.clone(), prm.key.clone()),
                ),
                _ => {
                    let editing = st.plug_edit.as_ref().is_some_and(|(a, b)| a == &p.id && b == &prm.key)
                        && st.field_focus == Some("plugin_param");
                    let lw = ui.f.width(PX, name).min(r.w / 3) + 16;
                    ui.text_in(PX, R::new(r.x, r.y, lw, r.h), name, t.text_dim);
                    let fr = R::new(r.x + lw, r.y, r.w - lw, r.h);
                    if editing {
                        ui.field(fr, &st.plug_field, "", true, false, Act::PlugField(p.id.clone(), prm.key.clone()));
                    } else {
                        let mut f = crate::ui::Field::default();
                        f.set(v.as_str().unwrap_or(""));
                        ui.field(fr, &f, "Enter — сохранить", false, false, Act::PlugField(p.id.clone(), prm.key.clone()));
                    }
                }
            }
        }
        if k % 2 == 1 {
            y += 34;
        }
        let ids: Vec<&str> = [p.man.launcher.as_ref().map(|l| l.prefix.as_str())]
            .into_iter()
            .flatten()
            .collect();
        if let Some(pre) = ids.first() {
            ui.text_in(
                PX,
                R::new(b.x, y, b.w, 18),
                &if pre.is_empty() {
                    crate::tf!("в лаунчере: на любой запрос", "in the launcher: any query").to_string()
                } else {
                    crate::tf!("в лаунчере: запрос с «{}»", "in the launcher: queries starting with “{}”", pre)
                },
                t.text_faint,
            );
            y += 24;
        }
        ui.cv.fill(R::new(b.x, y, b.w, 1), t.border);
        y += 12;
    }
}

/// плагин из текста plugin.toml: для снимков и тестов
#[cfg(test)]
pub(crate) fn sample(id: &str, toml: &str) -> Plugin {
    let man: Manifest = toml::from_str(toml).unwrap();
    Plugin {
        id: id.into(), dir: PathBuf::from("/нет").join(id), man, status: Status::Running, bars: HashMap::new(),
        widgets: HashMap::new(), popups: HashMap::new(), tiles: HashMap::new(), sig: vec![], proc: None, gen: 0, fails: vec![], grants: vec![],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn broken_and_endless_lines_do_not_stop_reading() {
        let mut raw = b"one\n\xff\xfe bad\n".to_vec();
        raw.extend(vec![b'x'; LINE_MAX * 2 + 10]);
        raw.extend(b"\ntwo\nlast");
        let mut got = vec![];
        read_lines(&raw[..], "t", |l| {
            got.push(l);
            true
        });
        assert_eq!(got.len(), 4, "{:?}", got.iter().map(|l| l.len()).collect::<Vec<_>>());
        assert_eq!((got[0].as_str(), got[2].as_str(), got[3].as_str()), ("one", "two", "last"));
        assert!(got[1].ends_with(" bad"));
    }

    #[test]
    fn only_a_prefixed_query_is_addressed_to_the_plugin() {
        let mut s = Shared::default();
        let (tx, _rx) = mpsc::sync_channel(1);
        s.senders.insert("w".into(), ("w ".into(), tx.clone()));
        s.senders.insert("any".into(), (String::new(), tx));
        assert!(s.addressed("w моск", "plugin:w:Москва"));
        assert!(!s.addressed("моск", "plugin:w:Москва"));
        assert!(!s.addressed("w моск", "plugin:any:Москва") && !s.addressed("w моск", "app:rio"));
    }

    #[test]
    fn plugin_text_is_one_short_line() {
        assert_eq!(clip("а\nб".into(), 10), "а б");
        assert_eq!(clip("я".repeat(500), 80).chars().count(), 80);
    }

    #[test]
    fn stop_lets_the_plugin_leave_by_itself_then_kills_the_group() {
        use std::os::unix::process::CommandExt;
        let run = |sh: &str| {
            Command::new("sh")
                .args(["-c", sh])
                .process_group(0)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap()
        };
        // вышел сам по EOF: успел написать прощание, SIGTERM не понадобился
        let mut c = run("cat >/dev/null; echo bye");
        let mut out = c.stdout.take().unwrap();
        drop(c.stdin.take());
        let t = Instant::now();
        reap(c);
        let mut s = String::new();
        out.read_to_string(&mut s).unwrap();
        assert_eq!(s, "bye\n");
        assert!(t.elapsed() < Duration::from_millis(3000));
        // не слушает ни EOF, ни SIGTERM, и завёл ребёнка: гасится вся группа
        let mut c = run("trap '' TERM; sleep 60 & echo $!; sleep 60; sleep 60");
        let mut line = String::new();
        BufReader::new(c.stdout.take().unwrap()).read_line(&mut line).unwrap();
        let kid: i32 = line.trim().parse().unwrap();
        reap(c);
        std::thread::sleep(Duration::from_millis(100));
        let state = std::fs::read_to_string(format!("/proc/{kid}/stat")).unwrap_or_default();
        assert!(state.is_empty() || state.contains(") Z"), "{state}");
    }

    #[test]
    fn example_manifests_are_valid() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/plugins");
        let mut n = 0;
        for e in std::fs::read_dir(root).unwrap().flatten() {
            if !e.path().is_dir() {
                continue;
            }
            let m = read_manifest(&e.path()).unwrap_or_else(|x| panic!("{:?}: {x}", e.path()));
            assert!(e.path().join(&m.exec).is_file());
            assert!(m.permissions.keys().all(|k| crate::plugbox::PERMS.iter().any(|p| p.0 == k)), "{:?}", m.permissions);
            assert!(m.tile.iter().all(|x| crate::gfx::has_icon(&x.icon)) && m.file_action.iter().all(|x| !x.types.is_empty()));
            for x in m.shot_tool.iter().chain(&m.shot_action) {
                assert!(!x.id.is_empty() && crate::gfx::has_icon(&x.icon), "{}", x.icon);
            }
            n += 1;
        }
        assert!(n >= 4);
    }
}
