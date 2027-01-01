'use strict';

// 設定程式前端：只讀寫設定檔與送指令，所有規則（假日、排程）都在 Rust 那邊算。

const invoke = (cmd, args) => window.__TAURI__.core.invoke(cmd, args);

const WEEKDAYS = ['一', '二', '三', '四', '五', '六', '日']; // ISO：1 = 星期一
const REPEAT_KINDS = [['once', '單次'], ['daily', '每天'], ['weekly', '每週'], ['monthly', '每月'], ['workdays', '工作日'], ['interval', '定時']];
const HOLIDAY_POLICIES = [['normal', '照常'], ['skip', '跳過'], ['nextWorkday', '順延'], ['prevWorkday', '提前']];
const MONTHLY_KINDS = [['day', '第幾號'], ['lastDay', '月底'], ['nthWeekday', '第幾個星期幾']];
const NTH_LABELS = ['第一個', '第二個', '第三個', '第四個', '最後一個'];
const INTERVAL_CHOICES = [15, 30, 45, 60, 90, 120];
/** 時間到跳確認框還是提示框（`petkit::reminders::Style`，用詞見 `CONTEXT.md`）。 */
const STYLE_CHOICES = [['confirm', '要按完成'], ['notice', '自己消失']];
const styleLabel = (style) => (STYLE_CHOICES.find(([v]) => v === style) ?? STYLE_CHOICES[0])[1];
/** 專注（番茄鐘）的時間選項（分鐘）與倒數顯示方式（`petkit::config::Countdown`）。 */
const FOCUS_CHOICES = [[15, '15 分'], [25, '25 分'], [30, '30 分'], [45, '45 分'], [50, '50 分']];
const SHORT_BREAK_CHOICES = [[3, '3 分'], [5, '5 分'], [10, '10 分']];
const LONG_BREAK_CHOICES = [[10, '10 分'], [15, '15 分'], [20, '20 分'], [30, '30 分']];
const COUNTDOWN_CHOICES = [['always', '一直顯示'], ['hover', '滑鼠移過去才顯示']];
/** 連點（`petkit::config::ClickerButton`、`ClickerMode`）。 */
const CLICKER_BUTTONS = [['left', '左鍵'], ['right', '右鍵']];
const CLICKER_MODES = [['burst', '點幾次就停'], ['repeat', '一直點到按停']];
/** 停止連點用哪個鍵：`same` = 開始的鍵再按一次（設定檔 `clickerStopKey` 是 null）。 */
const CLICKER_STOP_CHOICES = [['same', '同一個鍵'], ['split', '分開兩個鍵']];
/** 休息提醒：連續用電腦多久提醒一次（分鐘）。 */
const REST_CHOICES = [[30, '30 分'], [45, '45 分'], [50, '50 分'], [60, '1 小時'], [90, '1.5 小時']];
/** 新增提醒時一鍵套用：上班時間每隔一陣子提醒一下（自己消失，不用按）。`label` 是按鈕上的字，`title` 是套用後的提醒內容。 */
const TEMPLATES = [
  { label: '喝水', title: '喝水', everyMinutes: 60 },
  { label: '伸展', title: '起來伸展一下', everyMinutes: 90 },
  { label: '看遠方', title: '看看遠方，讓眼睛休息', everyMinutes: 30 },
];
const TEMPLATE_HOURS = ['09:00', '18:00'];
/** 桌寵的名字、牠怎麼叫你：都會放進講話泡泡，太長泡泡會塞不下。 */
const NAME_MAX = 20;
const NEVER_SLEEP_SECS = 365 * 24 * 3600;
const SLEEP_CHOICES = [[60, '1 分'], [180, '3 分'], [300, '5 分'], [600, '10 分'], [1800, '30 分'], [NEVER_SLEEP_SECS, '不睡']];
const SIZE_LABELS = ['小', '中', '大'];
const ROAM_CHOICES = [['screen', '整個螢幕'], ['inside', '只在範圍內'], ['avoid', '避開這些地方']];
const TALK_CHOICES = [['often', '常講'], ['sometimes', '偶爾'], ['never', '不講']];
/** 深淺色（`petkit::config::ColorScheme`）。 */
const COLOR_SCHEMES = [['system', '跟著系統'], ['light', '淺色'], ['dark', '深色']];
const DAY_KINDS = [['holiday', '放假'], ['workday', '上班']];
/** 動作速度：以規範預設為基準的倍率。 */
const SPEEDS = [['slow', '慢', 0.6], ['normal', '普通', 1], ['fast', '快', 1.5]];
const DEFAULT_VARIANT = 'default';
const PLAYER_TICK_MS = 50;
const TOAST_MS = 2200;
/** 失敗的通知留久一點：要讀完「怎麼了、怎麼辦」兩段。 */
const TOAST_ERROR_MS = 4500;
const CORE_POLL_MS = 3000;
/** 工作區的「5 分鐘前」多久更新一次：最小的單位就是分鐘。 */
const SAVED_LABEL_REFRESH_MS = 60_000;
const PREVIEW_DEBOUNCE_MS = 150;
/** 時間格停手多久才存（`timeSwitch`）：要比 Chromium 時間格「等第二個數字」的時間長，打得慢一點的「1、7」才不會先存成 01。 */
const TIME_COMMIT_DELAY_MS = 1500;
/** 核心還在查或下載，要繼續等結果。 */
const UPDATE_BUSY = ['checking', 'downloading'];
/** 沒指定頁（右鍵「設定…」）時開上次停的那頁（`loadLastPage`）；第一次、或讀不到時開側欄最上面這頁。 */
const DEFAULT_PAGE = 'pets';
const LAST_PAGE_KEY = 'lastPage';
/** 功能開關：設定檔 features 的欄位 → 名稱與它的頁面（側邊欄「功能」那一組）。 */
const FEATURES = [['reminders', '提醒', 'reminders'], ['windowRestore', '視窗歸位', 'windows'], ['workspaces', '工作區', 'workspaces'], ['focus', '專注', 'focus'], ['relay', '傳話', 'relay'], ['weather', '天氣', 'weather'], ['snip', '截圖', 'snip'], ['clicker', '連點', 'clicker']];
/** 天氣的資料來源（`petkit::weather::Source`）；名稱也是頁尾標出處用的。 */
const WEATHER_SOURCES = [['openMeteo', 'Open-Meteo'], ['cwa', '中央氣象署']];
/** 天氣的分類（`petkit::weather::Sky`）→ 圖示與名稱；圖示跟桌寵框上的同一套（`weather_module::sky_icon`）。 */
const SKIES = { clear: ['sun', '晴'], partlyCloudy: ['cloud-sun', '晴時多雲'], cloudy: ['cloud', '多雲'], fog: ['cloud-fog', '有霧'], rain: ['cloud-rain', '有雨'], thunder: ['cloud-lightning', '雷雨'], snow: ['snowflake', '下雪'] };
/** 天氣抓不到的原因（`petkit::weather::FetchError`）→ 接下來怎麼辦。授權碼在「資料來源」那一段改。 */
/** 天氣頁上面預報的分頁；桌寵講明天的框點進來停在明天（`WEATHER_TOMORROW_PAGE`）。 */
const FORECAST_DAYS = [['today', '今天'], ['tomorrow', '明天']];
const WEATHER_TOMORROW_PAGE = 'weather-tomorrow';
/** 溫度每幾個鐘點標一次數字（最高、最低、第一個、最後一個一定標），其他的滑過去看。 */
const TEMP_LABEL_EVERY = 3;
/** 溫度刻度至少涵蓋幾度：一天只差 1、2 度時，折線不會被放大成像是大起大落。 */
const TEMP_MIN_SPAN = 8;
/** 預報圖的高度（px）：溫度那段、降雨那段（含長條上面標數字的空間）。 */
const TEMP_CHART_H = 64;
const RAIN_CHART_H = 48;
const RAIN_LABEL_SPACE = 16;
/** 降雨長條最寬幾 px（圖表規範：長條不塞滿那一格），以及圖大概多寬（卡片 720 減左右內距）。 */
const RAIN_BAR_MAX_PX = 24;
const FORECAST_CHART_PX = 672;
const FORECAST_ERRORS = { network: '連不上天氣資料，等一下會自己再試', noKey: '還沒填氣象署的授權碼（在「資料來源」）', badKey: '氣象署的授權碼不對（在「資料來源」換一把）', badData: '天氣資料怪怪的，等一下會自己再試' };
/** 工作區每一項開好之後的樣子（`petkit::workspace::WindowState`）；一般的不在清單上標。 */
const WINDOW_STATES = [['normal', '一般'], ['maximized', '最大化'], ['minimized', '縮小']];
/** 傳話紀錄空著時給的例子。 */
const RELAY_EXAMPLE = 'Youban.exe --notice "要說的話"';
/** 印出完整傳話用法的指令（核心的 `RELAY_HELP_FLAG`）。 */
const RELAY_HELP_COMMAND = 'Youban.exe --relay-help';
const RELAY_NO_SENDER = '沒有署名';

const state = {
  page: DEFAULT_PAGE,
  // 圖鑑頁：找什麼、看哪一類、哪一隻排最前面。
  gallery: { query: '', filter: 'all', first: null },
  config: null,
  file: { reminders: [], anniversaries: [], dayOverrides: {} },
  /** 提醒頁停在哪個分頁（`REMINDER_TABS`）。 */
  reminderTab: null,
  /** 紀念日 id → `anniversary_info`（日期寫法、接下來幾次、還有幾天）。 */
  anniversaryInfo: {},
  /** 農曆月份、日子的寫法（`petkit::anniversary`）。 */
  lunarMonths: [],
  lunarDays: [],
  /** 從今天起官方日曆裡的國定假日、補班（`petkit::holidays::CalendarDay`）。 */
  officialDays: [],
  nextTimes: {},
  pets: [],
  /** 正在下載動作圖的那隻（id）。 */
  downloading: null,
  /** 正在下載給 AI 的製作包。 */
  kitDownloading: false,
  sizes: [],
  version: '',
  coreRunning: false,
  /** 專注／休息中「停止專注」按鈕的文字，沒在專注是 null。 */
  focusStopLabel: null,
  windows: [],
  /** 工作區（`petkit::workspace::Workspaces`）與清單上另外要顯示的字（`workspace_hints`：Claude 接哪一場、命令列從哪個資料夾開、每一套哪時候存的）。 */
  workspaces: { list: [] },
  workspaceHints: { sessions: {}, folders: {}, saved: {} },
  /** 項目 id → 那支程式自己的圖示（`workspace_icons`）；拿不到的用通用小圖示。 */
  workspaceIcons: {},
  /** 正在叫核心掃視窗：掃完之前會掃視窗的按鈕都不能按。每掃一次核心就換掉上一次的編號，疊著掃的話先跳出來的那份會對不上。 */
  capturing: false,
  /** 各工作區勾了哪幾項（工作區 id → Set）：只在畫面上，不存檔。 */
  workspaceChecked: {},
  autostart: null,
  autostartError: '',
  /** 檢查更新的進度（`petkit::update_status::UpdateStatus`），沒按過「檢查更新」是 null。 */
  update: null,
  /** 傳話紀錄（`petkit::relay_log::RelayLog`），還沒打開過那一頁是 null。 */
  relayLog: null,
  /** 天氣的地點清單（`petkit::weather::Town`）。 */
  towns: [],
  /** 天氣地點的「目前位置」：正在定位、上次失敗的原因（`LocateError`，沒有是 null）。 */
  locate: { busy: false, error: null },
  /** 氣象署授權碼：存過的末四碼（沒存是 null）、正在換、正在試、上次的錯誤。 */
  cwaKey: { tail: null, editing: false, saving: false, error: '' },
  /** 天氣頁上面的預報（`weather_forecast`）；還沒選地點、或核心還沒抓到這個地點的是 null。 */
  forecast: null,
  /** 預報看哪一天（`FORECAST_DAYS`）。 */
  weatherDay: 'today',
  /** 柚伴註冊不到的快捷鍵（`hotkey_status`）。 */
  hotkeyStatus: [],
  /** 正在錄哪一個快捷鍵（設定檔欄位名），沒在錄是 null。 */
  recording: null,
  /** 剛錄到、不能用的原因（欄位名 → `HOTKEY_ERRORS` 的鍵）。 */
  hotkeyError: {},
  /** 錄到的組合跟柚伴哪一個快捷鍵撞了（欄位名 → 撞到的那個欄位名）。 */
  hotkeyClash: {},
  /** 每組快捷鍵屬於哪個功能（欄位名 → `FEATURES` 的 key，`petkit::config::HOTKEY_FIELDS`）。 */
  hotkeyFeature: {},
};

// ---------- 小工具 ----------

function h(tag, props, ...children) {
  const el = document.createElement(tag);
  for (const [k, v] of Object.entries(props || {})) {
    if (k === 'class') el.className = v;
    else if (k.startsWith('on')) el.addEventListener(k.slice(2).toLowerCase(), v);
    else if (k === 'style') el.style.cssText = v;
    else if (k === 'value') el.value = v;
    else if (k === 'checked') el.checked = v;
    else if (v === true) el.setAttribute(k, '');
    else if (v !== false && v != null) el.setAttribute(k, v);
  }
  for (const c of children.flat()) {
    if (c == null || c === false) continue;
    el.append(c instanceof Node ? c : document.createTextNode(String(c)));
  }
  return el;
}

const icon = (name) => h('span', { class: 'icon', style: `--i:url(icons/${name}.svg)` });

function segmented(options, current, onPick) {
  return h('div', { class: 'segmented', role: 'group' },
    options.map(([value, label]) => h('button', { type: 'button', 'aria-pressed': String(value === current), onclick: () => onPick(value) }, label)));
}

/**
 * 刪不回來的操作先跳確認框：標題講要做什麼，`detail` 一行講後果，紅色那顆按鈕在右邊。
 * 焦點先放在「取消」，按 Esc 或點外面也是取消。回傳 true = 確定。
 */
function confirmDialog({ title, detail, confirm }) {
  return new Promise((resolve) => {
    const done = (ok) => {
      document.removeEventListener('keydown', onKey, true);
      backdrop.remove();
      resolve(ok);
    };
    const onKey = (e) => {
      if (e.key === 'Escape') {
        e.stopPropagation();
        done(false);
      }
    };
    const cancel = h('button', { class: 'btn btn-secondary', onclick: () => done(false) }, '取消');
    const dialog = h('div', { class: 'modal', role: 'alertdialog', 'aria-modal': 'true', 'aria-label': title, onclick: (e) => e.stopPropagation() },
      h('h2', {}, title),
      detail ? h('p', { class: 'modal-detail' }, detail) : null,
      h('div', { class: 'modal-foot' }, cancel, h('button', { class: 'btn btn-danger-solid', onclick: () => done(true) }, confirm)));
    const backdrop = h('div', { class: 'modal-backdrop', onclick: () => done(false) }, dialog);
    document.body.append(backdrop);
    document.addEventListener('keydown', onKey, true);
    cancel.focus();
  });
}

/** 底部的通知：做完了（`toast`）或失敗了（`toastError`）。跟哪一格設定有關的錯誤不用這個，用 `errorNote`。 */
function toast(text, error = false) {
  const el = document.getElementById('toast');
  el.classList.toggle('toast-error', error);
  el.setAttribute('role', error ? 'alert' : 'status');
  el.replaceChildren(...(error ? [icon('triangle-alert')] : []), text);
  // 先藏再出：上一則還在時，新的一樣從頭播出場（失敗的會再晃一次）。
  el.hidden = true;
  void el.offsetWidth;
  el.hidden = false;
  clearTimeout(toast.timer);
  toast.timer = setTimeout(() => { el.hidden = true; }, error ? TOAST_ERROR_MS : TOAST_MS);
}

/** 做了但沒成功、跟哪一格設定都無關的（下載、刪除、讀圖）：紅色的通知，晃一下。 */
function toastError(text) {
  toast(text, true);
}

// ---------- 錯誤訊息（設計系統「錯誤訊息」） ----------
// 每次 render 整頁重建，所以「剛出現」要自己記：畫過的錯誤（id → 字）這次 render 沒再畫就忘掉，
// 下次再出現（或換了字）才晃；重畫同一個錯誤不晃。

const shownErrors = new Map();
/** 這一輪 render 畫了哪幾個錯誤（不在 render 裡就是 null）。 */
let drawnErrors = null;

/** 這個錯誤是不是剛出現（畫出來時要晃）。 */
function freshError(id, text) {
  return shownErrors.get(id) !== text;
}

/**
 * 跟某一格設定有關的錯誤：放在那一格的標題底下，取代說明。`id` 分辨是哪一格的錯（決定晃不晃）；
 * `actions` 是接下來怎麼辦的按鈕，排在字後面。
 */
function errorNote(id, text, ...actions) {
  const fresh = freshError(id, text);
  shownErrors.set(id, text);
  drawnErrors?.add(id);
  const note = h('span', { class: `error-note${fresh ? ' shake' : ''}`, role: 'alert' }, icon('triangle-alert'), h('span', {}, text));
  return h('div', { class: 'error-action' }, note, ...actions);
}

/** render 前後叫：這一輪沒畫到的錯誤忘掉。 */
function beginErrors() {
  drawnErrors = new Set();
}
function endErrors() {
  for (const id of [...shownErrors.keys()]) if (!drawnErrors.has(id)) shownErrors.delete(id);
  drawnErrors = null;
}

const pad2 = (n) => String(n).padStart(2, '0');
const isoDate = (d) => `${d.getFullYear()}-${pad2(d.getMonth() + 1)}-${pad2(d.getDate())}`;
/** 本地時間，存檔用（後端的 `NaiveDateTime`）。 */
const isoDateTime = (d) => `${isoDate(d)}T${pad2(d.getHours())}:${pad2(d.getMinutes())}:${pad2(d.getSeconds())}`;
const parseDate = (s) => { const [y, m, d] = s.split('-').map(Number); return new Date(y, m - 1, d); };
const isoWeekday = (d) => ((d.getDay() + 6) % 7) + 1;
const shortDate = (s) => { const d = parseDate(s); return `${d.getMonth() + 1}/${d.getDate()}（${WEEKDAYS[isoWeekday(d) - 1]}）`; };

/** "2026-03-02T09:00:00" → 今天 09:00 / 明天 09:00 / 3/4（三）09:00 */
function friendlyWhen(at) {
  const [date, time] = at.split('T');
  const hm = time.slice(0, 5);
  const today = new Date();
  const tomorrow = new Date(today.getFullYear(), today.getMonth(), today.getDate() + 1);
  if (date === isoDate(today)) return `今天 ${hm}`;
  if (date === isoDate(tomorrow)) return `明天 ${hm}`;
  return `${shortDate(date)} ${hm}`;
}

/** 「2026/12/20 14:30」：滑鼠停在「3 天前」這種字上時給的準確時間。 */
const fullDateTime = (at) => at.slice(0, 16).replaceAll('-', '/').replace('T', ' ');

function repeatSummary(r) {
  const rep = r.repeat;
  switch (rep.kind) {
    case 'once': return `單次 · ${shortDate(r.startDate)}`;
    case 'daily': return '每天';
    case 'weekly': return `每週${rep.days.slice().sort().map((d) => WEEKDAYS[d - 1]).join('、')}`;
    case 'monthly': {
      const rule = rep.rule;
      if (rule.kind === 'day') return `每月 ${rule.day} 號`;
      if (rule.kind === 'lastDay') return '每月月底';
      return `每月${NTH_LABELS[rule.nth - 1]}星期${WEEKDAYS[rule.weekday - 1]}`;
    }
    case 'workdays': return '工作日';
    case 'interval': return `${r.time}～${rep.until} 每 ${rep.everyMinutes} 分鐘${rep.workdaysOnly ? ' · 上班日' : ''}`;
    default: return '';
  }
}

/** 自己就照上班日走的規則，沒有「遇到假日」這個選項。 */
const usesHolidayPolicy = (r) => !(r.repeat.kind === 'workdays' || (r.repeat.kind === 'interval' && r.repeat.workdaysOnly));
const holidayLabel = (p) => (HOLIDAY_POLICIES.find(([v]) => v === p) || [])[1];

// ---------- 主題（design/tokens.json → CSS 變數） ----------

function applyTokens(tokens) {
  const kebab = (s) => s.replace(/[A-Z]/g, (c) => `-${c.toLowerCase()}`);
  const palette = (p) => Object.entries(p).map(([k, v]) => `--color-${kebab(k)}:${v};`).join('');
  const flat = [];
  const walk = (obj, prefix) => {
    for (const [k, v] of Object.entries(obj)) {
      const name = `${prefix}-${kebab(k)}`;
      if (Array.isArray(v)) flat.push(`${name}:${v.join(',')};`);
      else if (typeof v === 'object') walk(v, name);
      else flat.push(`${name}:${v};`);
    }
  };
  for (const [section, value] of Object.entries(tokens)) if (section !== 'color') walk(value, `--${section}`);
  // 深淺色看 <html data-theme>（設定的 colorScheme）：system 跟著系統，light／dark 固定。
  const dark = `color-scheme:dark;${palette(tokens.color.dark)}`;
  const css = `:root{color-scheme:light;${palette(tokens.color.light)}${flat.join('')}}`
    + `@media (prefers-color-scheme: dark){:root:not([data-theme="light"]):not([data-theme="dark"]){${dark}}}`
    + `:root[data-theme="dark"]{${dark}}`;
  document.head.append(h('style', {}, css));
}

// ---------- 資料 ----------

async function loadReminders() {
  [state.file, state.officialDays] = await Promise.all([invoke('load_reminders'), invoke('official_days')]);
  state.file.dayOverrides = state.file.dayOverrides || {};
  state.file.anniversaries = state.file.anniversaries || [];
  await refreshNextTimes();
}

async function refreshNextTimes() {
  const entries = await Promise.all(state.file.reminders.map(async (r) => {
    const items = await invoke('preview', { reminder: r, overrides: state.file.dayOverrides });
    const fire = items.find((i) => i.kind === 'fire');
    return [r.id, fire ? fire.at : null];
  }));
  state.nextTimes = Object.fromEntries(entries);
  const infos = await Promise.all(state.file.anniversaries.map(async (a) => [a.id, await invoke('anniversary_info', { anniversary: a })]));
  state.anniversaryInfo = Object.fromEntries(infos);
}

async function saveReminders() {
  await invoke('save_reminders', { file: state.file });
  await refreshNextTimes();
}

async function saveConfig() {
  await invoke('save_config', { config: state.config });
}

/** 「看看樣子」：叫核心在桌寵頭上跳一個那種框（`style` 同提醒檔的代號）。 */
function previewButton(style, title) {
  return h('button', { class: 'btn btn-secondary btn-small', disabled: !state.coreRunning, onclick: () => invoke('send_core', { command: { cmd: 'testReminder', style, title } }) }, icon('play'), '看看樣子');
}

/**
 * 頁面裡的一段：標題同時是側邊欄底下的子分類（`renderSubnav` 從畫好的頁面收集），點子分類捲到這一段。
 * 設定照「在調什麼」分段，不分「常用／不常用」：要找一項設定時看標題就知道在哪一段。
 */
function subSection(title, ...children) {
  return h('section', { class: 'section', 'data-sub': title }, h('h2', {}, title), ...children);
}

/** 設定列：左邊標題（可帶圖示與一行小字），右邊控制項。 */
function settingRow(title, control, desc) {
  return h('div', { class: 'setting' },
    h('div', { class: 'setting-main' }, h('div', { class: 'setting-title' }, title), desc ? h('div', { class: 'setting-desc' }, desc) : null),
    control);
}

/** 表單欄位：標籤永遠在上面（不拿 placeholder 當標籤）。 */
function field(label, control, id) {
  return h('div', { class: 'field' }, h('label', { for: id }, label), control);
}

/** 直接改設定檔某個欄位的開關。 */
function configSwitch(key, label) {
  return h('label', { class: 'switch' },
    h('input', { type: 'checkbox', checked: state.config[key], 'aria-label': label, onchange: async (e) => { state.config[key] = e.target.checked; await saveConfig(); render(); } }),
    h('span'));
}

async function setFeature(key, on) {
  state.config.features[key] = on;
  forgetHotkeyErrors(key, on);
  if (on) await turnOnFeatureHotkeys(key);
  await saveConfig();
  render();
}

/** 功能頁的標題：名稱旁邊就是這個功能的開關。 */
function featureTitle(key) {
  const [, name] = FEATURES.find(([k]) => k === key);
  return h('div', { class: 'row' },
    h('h1', {}, name),
    h('label', { class: 'switch' },
      h('input', { type: 'checkbox', checked: state.config.features[key], 'aria-label': name, onchange: (e) => setFeature(key, e.target.checked) }),
      h('span')));
}

/** 功能關著時，那一頁只留標題（含開關）。 */
function featureOff(page, key) {
  if (state.config.features[key]) return false;
  const [, name] = FEATURES.find(([k]) => k === key);
  page.append(h('div', { class: 'page-head' }, featureTitle(key)));
  page.append(h('div', { class: 'card empty' },
    h('img', { src: currentPetImage(), alt: '' }),
    h('div', { class: 'empty-title' }, `${name}已關閉`)));
  return true;
}

// ---------- 頁面：提醒 ----------

// 一頁放三個分頁：提醒、紀念日、假日（都屬於「提醒」這個功能，共用標題旁的開關）。

const REMINDER_TABS = [['reminders', '提醒'], ['anniversaries', '紀念日'], ['days', '假日']];
const DEFAULT_REMINDER_TAB = 'reminders';
/** 右鍵選單「新增提醒…」叫來的頁名（`petcore` 的 `SETTINGS_PAGE_ADD_REMINDER`）：提醒頁，並打開新增的編輯框。 */
const ADD_REMINDER_PAGE = 'add-reminder';
/** 記住上次停在哪個分頁（只是方便，讀不到就回第一個）。 */
const REMINDER_TAB_KEY = 'reminderTab';

function loadReminderTab() {
  try {
    const tab = localStorage.getItem(REMINDER_TAB_KEY);
    return REMINDER_TABS.some(([id]) => id === tab) ? tab : DEFAULT_REMINDER_TAB;
  } catch {
    return DEFAULT_REMINDER_TAB;
  }
}

function setReminderTab(tab) {
  state.reminderTab = tab;
  try { localStorage.setItem(REMINDER_TAB_KEY, tab); } catch { /* 存不了下次就回第一個 */ }
  render();
}

function reminderTabs() {
  const counts = { reminders: state.file.reminders.length, anniversaries: state.file.anniversaries.length };
  const ids = REMINDER_TABS.map(([id]) => id);
  // 換分頁會整頁重畫、按鈕被換掉：焦點要放回新的那顆，不然左右鍵就沒作用了。
  const select = (id) => {
    setReminderTab(id);
    document.getElementById(`tab-${id}`)?.focus();
  };
  // 左右鍵換分頁（tablist 的慣例）。
  const onKey = (e) => {
    const step = { ArrowRight: 1, ArrowLeft: -1 }[e.key];
    if (step) select(ids[(ids.indexOf(state.reminderTab) + step + ids.length) % ids.length]);
  };
  return h('div', { class: 'tabs', role: 'tablist', 'aria-label': '提醒的分頁' }, REMINDER_TABS.map(([id, label]) => {
    const on = state.reminderTab === id;
    return h('button', { type: 'button', role: 'tab', id: `tab-${id}`, 'aria-selected': String(on), tabindex: on ? 0 : -1, onclick: () => select(id), onkeydown: onKey },
      label, counts[id] ? h('span', { class: 'tab-count' }, String(counts[id])) : null);
  }));
}

function renderReminders(page) {
  if (featureOff(page, 'reminders')) return;
  const tab = state.reminderTab;
  const add = { reminders: ['新增提醒', () => openEditor(null)], anniversaries: ['新增紀念日', () => openAnniversary(null)] }[tab];
  page.append(h('div', { class: 'page-head' },
    featureTitle('reminders'),
    add ? h('button', { class: 'btn btn-primary', onclick: add[1] }, icon('plus'), add[0]) : null));
  page.append(reminderTabs());
  const panel = h('div', { class: 'tab-panel', role: 'tabpanel', 'aria-labelledby': `tab-${tab}` });
  ({ reminders: renderReminderList, anniversaries: renderAnniversaries, days: renderDays })[tab](panel);
  page.append(panel);
}

function renderDays(panel) {
  panel.append(renderExtraDays(), renderOfficialDays());
}

function renderReminderList(page) {
  const sorted = state.file.reminders.slice().sort((a, b) => {
    const ta = state.nextTimes[a.id] || '9999', tb = state.nextTimes[b.id] || '9999';
    return (a.enabled === b.enabled ? 0 : a.enabled ? -1 : 1) || ta.localeCompare(tb);
  });
  if (!sorted.length) {
    page.append(h('div', { class: 'card empty' },
      h('img', { src: currentPetImage(), alt: '' }),
      h('div', { class: 'empty-title' }, '還沒有提醒'),
      h('button', { class: 'btn btn-primary', onclick: () => openEditor(null) }, icon('plus'), '新增提醒')));
  } else {
    page.append(h('div', { class: 'card list' }, sorted.map(reminderRow)));
  }
  const setRest = async (key, value) => { state.config[key] = value; await saveConfig(); render(); };
  const rest = state.config.restReminder;
  page.append(h('section', { class: 'section' },
    h('h2', {}, '休息提醒'),
    h('div', { class: 'card' },
      settingRow('連續用電腦太久提醒起來動一動', configSwitch('restReminder', '休息提醒')),
      rest ? settingRow('連續用多久', segmented(REST_CHOICES, state.config.restEveryMinutes, (v) => setRest('restEveryMinutes', v))) : null,
      rest ? settingRow('跳出方式', segmented(STYLE_CHOICES, state.config.restStyle, (v) => setRest('restStyle', v))) : null)));
  page.append(boxesFoot());
}

/** 提醒、紀念日分頁底下：提醒音與「稍後」是所有框共用的，設定在一般頁。 */
function boxesFoot() {
  return h('div', { class: 'tab-foot' },
    icon('bell'), '提醒音、「稍後」的時間在「一般」',
    h('button', { class: 'btn btn-ghost btn-small', onclick: async () => {
      await go('general');
      jumpToSub(BOXES_TITLE);
    } }, '去設定', icon('chevron-right')));
}

// ---------- 紀念日 ----------
// 每年同一天（國曆或農曆），一筆可以有好幾個「提前幾天、幾點」的提醒；一律跳確認框。

/** 提前幾天的選項（0 = 當天）。 */
const DAYS_BEFORE_CHOICES = [0, 1, 2, 3, 5, 7, 14, 30];
/** 一筆紀念日最多幾個提醒。 */
const ALERTS_MAX = 5;
const NEW_ALERTS = [{ daysBefore: 3, time: '09:00' }, { daysBefore: 0, time: '09:00' }];
/** 國曆每個月最多幾天（2 月給 29，平年那天照 2/28 過）。 */
const SOLAR_MONTH_DAYS = [31, 29, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
const LUNAR_MONTH_DAYS = 30;
const ANNIVERSARY_TITLE_MAX = 30;

const daysBeforeLabel = (n) => (n === 0 ? '當天' : n === 1 ? '前一天' : `${n} 天前`);

/** 「3 天前、當天 09:00」；時間不一樣就各寫各的。 */
function alertsSummary(alerts) {
  const sorted = alerts.slice().sort((a, b) => b.daysBefore - a.daysBefore);
  const sameTime = sorted.every((a) => a.time === sorted[0].time);
  return sameTime
    ? `${sorted.map((a) => daysBeforeLabel(a.daysBefore)).join('、')} ${sorted[0]?.time ?? ''}`
    : sorted.map((a) => `${daysBeforeLabel(a.daysBefore)} ${a.time}`).join('、');
}

/** 「今天」「明天」「12 天後」的那顆。 */
function countdown(daysLeft) {
  if (daysLeft == null) return null;
  if (daysLeft <= 1) return h('div', { class: 'countdown soon' }, h('span', { class: 'countdown-num' }, daysLeft === 0 ? '今天' : '明天'));
  return h('div', { class: 'countdown' }, h('span', { class: 'countdown-num' }, String(daysLeft)), h('span', { class: 'countdown-unit' }, '天後'));
}

function renderAnniversaries(page) {
  const list = state.file.anniversaries.slice().sort((a, b) => {
    const da = state.anniversaryInfo[a.id]?.daysLeft ?? Infinity, db = state.anniversaryInfo[b.id]?.daysLeft ?? Infinity;
    return (a.enabled === b.enabled ? 0 : a.enabled ? -1 : 1) || da - db;
  });
  page.append(list.length
    ? h('div', { class: 'card list' }, list.map(anniversaryRow))
    : h('div', { class: 'card empty' },
      h('img', { src: currentPetImage(), alt: '' }),
      h('div', { class: 'empty-title' }, '還沒有紀念日'),
      h('div', { class: 'empty-desc' }, '生日、紀念日記一次，每年都會提醒，農曆也可以'),
      h('button', { class: 'btn btn-primary', onclick: () => openAnniversary(null) }, icon('plus'), '新增紀念日')));
  page.append(boxesFoot());
}

function anniversaryRow(a) {
  const info = state.anniversaryInfo[a.id];
  const next = info?.upcoming[0];
  const date = next ? parseDate(next.date) : null;
  const lunar = a.date.calendar === 'lunar';
  const toggle = h('label', { class: 'switch', onclick: (e) => e.stopPropagation(), title: a.enabled ? '暫停這個紀念日' : '恢復這個紀念日' },
    h('input', { type: 'checkbox', checked: a.enabled, 'aria-label': `${a.title} 啟用`, onchange: async (e) => { a.enabled = e.target.checked; await saveReminders(); render(); } }),
    h('span'));
  return h('div', { class: `list-row clickable day-row${a.enabled ? '' : ' off'}`, onclick: () => openAnniversary(a) },
    date
      ? h('div', { class: 'date-tile', 'aria-hidden': 'true' }, h('span', { class: 'date-tile-month' }, `${date.getMonth() + 1} 月`), h('span', { class: 'date-tile-day' }, String(date.getDate())))
      : h('span', { class: 'row-dot' }, icon('cake')),
    h('div', { class: 'row-main' },
      h('div', { class: 'row-title', title: a.title }, a.title),
      h('div', { class: 'row-meta' },
        lunar && info ? h('span', { class: 'tag tag-accent' }, info.label) : null,
        next?.nth > 0 ? h('span', { class: 'tag' }, `滿 ${next.nth} 年`) : null,
        a.alerts.length ? h('span', { class: 'tag' }, icon('bell'), alertsSummary(a.alerts)) : null)),
    a.enabled ? countdown(info?.daysLeft) : null,
    toggle);
}

function newAnniversary() {
  const today = new Date();
  return {
    id: (crypto.randomUUID && crypto.randomUUID()) || String(Date.now()),
    title: '',
    enabled: true,
    date: { calendar: 'solar', month: today.getMonth() + 1, day: today.getDate() },
    year: null,
    alerts: structuredClone(NEW_ALERTS),
  };
}

function openAnniversary(existing) {
  const ed = { draft: structuredClone(existing || newAnniversary()), isNew: !existing, info: null };
  openDrawer((drawer) => drawAnniversary(drawer, ed));
  refreshAnniversaryPreview(ed);
  setTimeout(() => document.getElementById('anniv-title')?.focus(), 50);
}

const anniversaryValid = (a) => a.title.trim() && a.alerts.length > 0 && a.alerts.every((x) => x.time);

function refreshAnniversaryPreview(ed) {
  clearTimeout(refreshAnniversaryPreview.timer);
  refreshAnniversaryPreview.timer = setTimeout(async () => {
    ed.info = await invoke('anniversary_info', { anniversary: ed.draft });
    drawAnniversaryPreview(ed);
  }, PREVIEW_DEBOUNCE_MS);
}

function drawAnniversaryPreview(ed) {
  const box = document.getElementById('anniv-preview');
  if (!box || !ed.info) return;
  box.replaceChildren(...ed.info.upcoming.map((o, i) => {
    const d = parseDate(o.date);
    return h('div', { class: 'preview-row' },
      h('span', { class: 'when' }, `${d.getFullYear()}/${d.getMonth() + 1}/${d.getDate()}（${WEEKDAYS[isoWeekday(d) - 1]}）`),
      o.nth > 0 ? h('span', { class: 'tag' }, `滿 ${o.nth} 年`) : null,
      i === 0 && ed.info.daysLeft != null ? h('span', { class: 'tag tag-accent' }, ed.info.daysLeft === 0 ? '今天' : `${ed.info.daysLeft} 天後`) : null);
  }));
}

function drawAnniversary(drawer, ed) {
  const a = ed.draft;
  const lunar = a.date.calendar === 'lunar';
  const redraw = () => { drawAnniversary(drawer, ed); refreshAnniversaryPreview(ed); };
  const saveBtn = () => document.getElementById('anniv-save');
  const revalidate = () => { saveBtn().disabled = !anniversaryValid(a); };

  const monthNames = lunar ? state.lunarMonths : Array.from({ length: 12 }, (_, i) => `${i + 1} 月`);
  const dayCount = lunar ? LUNAR_MONTH_DAYS : SOLAR_MONTH_DAYS[a.date.month - 1];
  const dayName = (d) => (lunar ? state.lunarDays[d - 1] : `${d} 日`);
  const monthSelect = h('select', { class: 'select', 'aria-label': '月', onchange: (e) => {
    a.date.month = Number(e.target.value);
    if (!lunar) a.date.day = Math.min(a.date.day, SOLAR_MONTH_DAYS[a.date.month - 1]);
    redraw();
  } }, monthNames.map((name, i) => h('option', { value: i + 1, selected: a.date.month === i + 1 }, name)));
  const daySelect = h('select', { class: 'select', 'aria-label': '日', onchange: (e) => { a.date.day = Number(e.target.value); redraw(); } },
    Array.from({ length: dayCount }, (_, i) => h('option', { value: i + 1, selected: a.date.day === i + 1 }, dayName(i + 1))));

  const alertRow = (alert, i) => h('div', { class: 'alert-row' },
    h('select', { class: 'select', 'aria-label': `第 ${i + 1} 個提醒提前幾天`, onchange: (e) => { alert.daysBefore = Number(e.target.value); refreshAnniversaryPreview(ed); } },
      DAYS_BEFORE_CHOICES.map((n) => h('option', { value: n, selected: alert.daysBefore === n }, daysBeforeLabel(n)))),
    h('input', { class: 'input input-time', type: 'time', value: alert.time, 'aria-label': `第 ${i + 1} 個提醒幾點`, onchange: (e) => { alert.time = e.target.value; revalidate(); } }),
    h('button', { type: 'button', class: 'btn btn-ghost btn-small', 'aria-label': `刪掉第 ${i + 1} 個提醒`, disabled: a.alerts.length === 1, onclick: () => { a.alerts.splice(i, 1); redraw(); } }, icon('x')));

  const deleteBtn = ed.isNew ? null : h('button', {
    class: 'btn btn-danger',
    onclick: async () => {
      if (!await confirmDialog({ title: `刪除「${a.title}」？`, confirm: '刪除' })) return;
      state.file.anniversaries = state.file.anniversaries.filter((x) => x.id !== a.id);
      await saveReminders();
      closeEditor();
      toast('已刪除');
      render();
    },
  }, icon('trash-2'), '刪除');

  const scrolled = drawer.querySelector('.drawer-body')?.scrollTop ?? 0;
  drawer.replaceChildren(
    h('div', { class: 'drawer-head' },
      h('h2', {}, ed.isNew ? '新增紀念日' : '編輯紀念日'),
      h('button', { class: 'btn btn-ghost btn-small', 'aria-label': '關閉', onclick: closeEditor }, icon('x'))),
    h('div', { class: 'drawer-body' },
      field('名稱', h('input', { id: 'anniv-title', class: 'input', placeholder: '例：媽媽生日、結婚紀念日', value: a.title, maxlength: ANNIVERSARY_TITLE_MAX,
        oninput: (e) => { a.title = e.target.value; revalidate(); } }), 'anniv-title'),
      h('div', { class: 'field' }, h('span', { class: 'field-label' }, '日期'),
        segmented([['solar', '國曆'], ['lunar', '農曆']], a.date.calendar, (c) => {
          a.date = c === 'lunar' ? { calendar: c, month: a.date.month, day: Math.min(a.date.day, LUNAR_MONTH_DAYS), leap: false } : { calendar: c, month: a.date.month, day: Math.min(a.date.day, SOLAR_MONTH_DAYS[a.date.month - 1]) };
          redraw();
        }),
        h('div', { class: 'row' }, monthSelect, daySelect,
          lunar ? h('label', { class: 'check' }, h('input', { type: 'checkbox', checked: !!a.date.leap, onchange: (e) => { a.date.leap = e.target.checked; redraw(); } }), '閏月') : null)),
      field('哪一年（選填）', h('input', { id: 'anniv-year', class: 'input input-year', type: 'number', min: 1901, max: 2100, placeholder: '例：1966', value: a.year ?? '',
        onchange: (e) => { const y = Number(e.target.value); a.year = e.target.value && y >= 1901 && y <= 2100 ? y : null; refreshAnniversaryPreview(ed); } }), 'anniv-year'),
      h('div', { class: 'field' }, h('span', { class: 'field-label' }, '提醒'),
        h('div', { class: 'alert-list' }, a.alerts.map(alertRow)),
        a.alerts.length < ALERTS_MAX ? h('div', {}, h('button', { type: 'button', class: 'btn btn-ghost btn-small', onclick: () => {
          const used = new Set(a.alerts.map((x) => x.daysBefore));
          a.alerts.push({ daysBefore: DAYS_BEFORE_CHOICES.find((n) => !used.has(n)) ?? 0, time: a.alerts.at(-1)?.time ?? '09:00' });
          redraw();
        } }, icon('plus'), '再加一個提醒')) : null),
      h('div', { class: 'field' }, h('span', { class: 'field-label' }, '接下來'), h('div', { class: 'preview', id: 'anniv-preview' }))),
    h('div', { class: 'drawer-foot' },
      deleteBtn,
      h('span', { class: 'spacer' }),
      h('button', { class: 'btn btn-ghost', onclick: closeEditor }, '取消'),
      h('button', { id: 'anniv-save', class: 'btn btn-primary', disabled: !anniversaryValid(a), onclick: async () => {
        a.title = a.title.trim();
        const i = state.file.anniversaries.findIndex((x) => x.id === a.id);
        if (i >= 0) state.file.anniversaries[i] = a; else state.file.anniversaries.push(a);
        await saveReminders();
        closeEditor();
        toast('已儲存');
        render();
      } }, icon('check'), '儲存')));
  drawAnniversaryPreview(ed);
  drawer.querySelector('.drawer-body').scrollTop = scrolled;
}

// ---------- 國定假日與補班 ----------
// 開著 = 照官方日曆；關掉 = 在 dayOverrides 寫成平常那樣（國定假日照常上班、補班照常放假）。

const opposite = (kind) => (kind === 'holiday' ? 'workday' : 'holiday');
const officialOn = (d) => (state.file.dayOverrides[d.date] ?? d.kind) === d.kind;
const isOfficialDate = (date) => state.officialDays.some((d) => d.date === date);

async function setOfficialDays(days, on) {
  for (const d of days) {
    if (on) delete state.file.dayOverrides[d.date];
    else state.file.dayOverrides[d.date] = opposite(d.kind);
  }
  await saveReminders();
  render();
}

function renderOfficialDays() {
  const days = state.officialDays;
  const onCount = days.filter(officialOn).length;
  const byYear = Map.groupBy(days, (d) => d.date.slice(0, 4));
  return h('section', { class: 'section' },
    h('div', { class: 'section-head' },
      h('h2', {}, '國定假日與補班'),
      days.length ? h('div', { class: 'section-actions' },
        h('button', { class: 'btn btn-ghost btn-small', disabled: onCount === days.length, onclick: () => setOfficialDays(days, true) }, icon('check'), '全部開啟'),
        h('button', { class: 'btn btn-ghost btn-small', disabled: onCount === 0, onclick: () => setOfficialDays(days, false) }, icon('x'), '全部關閉')) : null),
    days.length
      ? h('div', { class: 'card list' }, [...byYear].flatMap(([year, list]) => [h('div', { class: 'list-year' }, `${year} 年`), ...list.map(officialRow)]))
      : h('div', { class: 'card list' }, h('div', { class: 'list-row list-note' }, icon('calendar-off'), '接下來沒有國定假日，新的行事曆公布後會自動出現')));
}

function officialRow(d) {
  const on = officialOn(d);
  const holiday = d.kind === 'holiday';
  const date = parseDate(d.date);
  const name = d.note || (holiday ? '放假' : '補班');
  return h('div', { class: `list-row day-row official-row${on ? '' : ' off'}` },
    h('div', { class: `date-tile${holiday ? '' : ' work'}`, 'aria-hidden': 'true' },
      h('span', { class: 'date-tile-month' }, `${date.getMonth() + 1} 月`),
      h('span', { class: 'date-tile-day' }, String(date.getDate()))),
    h('div', { class: 'row-main' },
      h('div', { class: 'row-title', title: name }, name),
      h('div', { class: 'row-meta' },
        h('span', {}, `星期${WEEKDAYS[isoWeekday(date) - 1]}`),
        on
          ? h('span', { class: `tag${holiday ? ' tag-accent' : ''}` }, holiday ? '放假' : '補班')
          : h('span', { class: 'tag tag-off' }, holiday ? '照常上班' : '照常放假'))),
    h('label', { class: 'switch' },
      h('input', { type: 'checkbox', checked: on, 'aria-label': `${shortDate(d.date)} ${name}`, onchange: (e) => setOfficialDays([d], e.target.checked) }),
      h('span')));
}

function reminderRow(r) {
  const next = state.nextTimes[r.id];
  const toggle = h('label', { class: 'switch', onclick: (e) => e.stopPropagation(), title: r.enabled ? '暫停這則提醒' : '恢復這則提醒' },
    h('input', { type: 'checkbox', checked: r.enabled, 'aria-label': `${r.title} 啟用`, onchange: async (e) => { r.enabled = e.target.checked; await saveReminders(); render(); } }),
    h('span'));
  return h('div', { class: `list-row clickable${r.enabled ? '' : ' off'}`, onclick: () => openEditor(r) },
    h('span', { class: `row-dot${r.enabled ? '' : ' muted'}`, title: styleLabel(r.style) }, icon(r.style === 'notice' ? 'message-dots' : 'bell')),
    h('div', { class: 'row-main' },
      h('div', { class: 'row-when' }, r.enabled ? (next ? friendlyWhen(next) : '不會再響') : '已暫停'),
      h('div', { class: 'row-title' }, r.title),
      h('div', { class: 'row-meta' },
        h('span', { class: 'tag' }, icon('clock'), repeatSummary(r)),
        usesHolidayPolicy(r) && r.holiday !== 'normal' ? h('span', { class: 'tag tag-accent' }, icon('calendar-off'), `遇假日${holidayLabel(r.holiday)}`) : null)),
    toggle);
}

function renderExtraDays() {
  // 國定假日、補班那幾天在下面那塊開關，這裡只列使用者自己加的額外上班／放假日。
  const entries = Object.entries(state.file.dayOverrides).filter(([date]) => !isOfficialDate(date)).sort(([a], [b]) => a.localeCompare(b));
  const draft = { date: isoDate(new Date()), kind: 'holiday' };
  const kindPicker = h('div');
  const drawKind = () => { kindPicker.replaceChildren(segmented(DAY_KINDS, draft.kind, (v) => { draft.kind = v; drawKind(); })); };
  drawKind();
  const dateInput = h('input', { class: 'input', type: 'date', value: draft.date, 'aria-label': '日期', onchange: (e) => { draft.date = e.target.value; } });
  return h('section', { class: 'section' },
    h('h2', {}, '額外上班／放假日'),
    h('div', { class: 'card list' },
      entries.map(([date, kind]) => h('div', { class: 'list-row' },
        h('div', { class: 'row-main' }, h('div', { class: 'row-title' }, shortDate(date))),
        h('span', { class: `tag${kind === 'holiday' ? ' tag-accent' : ''}` }, (DAY_KINDS.find(([v]) => v === kind) || [])[1]),
        h('button', { class: 'btn btn-ghost btn-small', 'aria-label': `移除 ${shortDate(date)}`, onclick: async () => { delete state.file.dayOverrides[date]; await saveReminders(); render(); } }, icon('x')))),
      h('div', { class: 'list-row' },
        h('div', { class: 'row' }, dateInput, kindPicker),
        h('div', { style: 'flex:1' }),
        h('button', { class: 'btn btn-secondary btn-small', onclick: async () => {
          if (!draft.date) return;
          state.file.dayOverrides[draft.date] = draft.kind;
          await saveReminders();
          toast('已加入');
          render();
        } }, icon('plus'), '加入'))));
}

// ---------- 提醒編輯面板 ----------

function newReminder() {
  const now = new Date();
  return {
    id: (crypto.randomUUID && crypto.randomUUID()) || String(Date.now()),
    title: '',
    enabled: true,
    time: `${pad2((now.getHours() + 1) % 24)}:00`,
    repeat: { kind: 'daily' },
    holiday: 'normal',
    startDate: isoDate(now),
    style: 'confirm',
  };
}

function repeatDefaults(kind, r) {
  const today = parseDate(r.startDate);
  switch (kind) {
    case 'weekly': return { kind, days: [isoWeekday(today)] };
    case 'monthly': return { kind, rule: { kind: 'day', day: today.getDate() } };
    case 'interval': return { kind, everyMinutes: 60, until: '18:00', workdaysOnly: true };
    default: return { kind };
  }
}

let editor = null;

function openEditor(existing) {
  editor = { draft: structuredClone(existing || newReminder()), isNew: !existing, preview: [] };
  document.getElementById('drawer-backdrop').hidden = false;
  const drawer = document.getElementById('drawer');
  drawer.setAttribute('aria-hidden', 'false');
  drawEditor();
  requestAnimationFrame(() => drawer.classList.add('open'));
  updatePreview();
  setTimeout(() => drawer.querySelector('#title')?.focus(), 50);
}

function closeEditor() {
  const drawer = document.getElementById('drawer');
  drawer.classList.remove('open');
  drawer.setAttribute('aria-hidden', 'true');
  document.getElementById('drawer-backdrop').hidden = true;
  // 還沒跑的預覽一起取消：不然緊接著打開的別的框（紀念日、桌寵）也叫 `editor`，會被當成提醒去預覽。
  clearTimeout(updatePreview.timer);
  editor = null;
}

function updatePreview() {
  clearTimeout(updatePreview.timer);
  updatePreview.timer = setTimeout(async () => {
    if (!editor) return;
    editor.preview = await invoke('preview', { reminder: editor.draft, overrides: state.file.dayOverrides });
    drawPreview();
  }, PREVIEW_DEBOUNCE_MS);
}

function changed() {
  drawEditor();
  updatePreview();
}

/** 打字型的欄位（時間、日期）改了：不重畫抽屜 —— 重畫會把輸入框換掉，打到一半的數字就跳開了（打 30 變 03）。 */
function edited() {
  document.getElementById('save-btn').disabled = !editorValid(editor.draft);
  updatePreview();
}

function editorValid(r) {
  return r.title.trim() && r.time && !(r.repeat.kind === 'weekly' && !r.repeat.days.length);
}

function drawEditor() {
  const r = editor.draft;
  const drawer = document.getElementById('drawer');

  const repeatExtra = (() => {
    const rep = r.repeat;
    if (rep.kind === 'once') {
      return field('日期', h('input', { id: 'once-date', class: 'input', type: 'date', value: r.startDate, onchange: (e) => { r.startDate = e.target.value; edited(); } }), 'once-date');
    }
    if (rep.kind === 'weekly') {
      return h('div', { class: 'field' }, h('span', { class: 'field-label' }, '星期'),
        h('div', { class: 'chips' }, WEEKDAYS.map((label, i) => {
          const day = i + 1;
          const on = rep.days.includes(day);
          return h('button', { type: 'button', class: 'chip', 'aria-pressed': String(on), 'aria-label': `星期${label}`, onclick: () => {
            rep.days = on ? rep.days.filter((d) => d !== day) : [...rep.days, day].sort();
            changed();
          } }, label);
        })));
    }
    if (rep.kind === 'monthly') {
      const rule = rep.rule;
      const daySelect = h('select', { class: 'select', 'aria-label': '幾號', onchange: (e) => { rule.day = Number(e.target.value); changed(); } },
        Array.from({ length: 31 }, (_, i) => h('option', { value: i + 1, selected: rule.day === i + 1 }, `${i + 1} 號`)));
      const nthSelect = h('select', { class: 'select', 'aria-label': '第幾個', onchange: (e) => { rule.nth = Number(e.target.value); changed(); } },
        NTH_LABELS.map((label, i) => h('option', { value: i + 1, selected: rule.nth === i + 1 }, label)));
      const wdSelect = h('select', { class: 'select', 'aria-label': '星期幾', onchange: (e) => { rule.weekday = Number(e.target.value); changed(); } },
        WEEKDAYS.map((label, i) => h('option', { value: i + 1, selected: rule.weekday === i + 1 }, `星期${label}`)));
      return h('div', { class: 'field' }, h('span', { class: 'field-label' }, '哪一天'),
        segmented(MONTHLY_KINDS, rule.kind, (k) => {
          const today = parseDate(r.startDate);
          rep.rule = k === 'day' ? { kind: k, day: today.getDate() } : k === 'lastDay' ? { kind: k } : { kind: k, nth: Math.min(5, Math.ceil(today.getDate() / 7)), weekday: isoWeekday(today) };
          changed();
        }),
        rule.kind === 'day' ? h('div', { class: 'row' }, daySelect) : null,
        rule.kind === 'nthWeekday' ? h('div', { class: 'row' }, nthSelect, wdSelect) : null);
    }
    if (rep.kind === 'interval') {
      // 開始、結束、間隔放在同一塊：上面那格「時間」選定時時不出現，開始時間就在這裡。
      return h('div', { class: 'field' }, h('span', { class: 'field-label' }, '時段'),
        h('div', { class: 'row' },
          '從',
          h('input', { id: 'time', class: 'input input-time', type: 'time', value: r.time, 'aria-label': '從幾點', onchange: (e) => { r.time = e.target.value; edited(); } }),
          '到',
          h('input', { class: 'input input-time', type: 'time', value: rep.until, 'aria-label': '到幾點', onchange: (e) => { rep.until = e.target.value; edited(); } })),
        h('div', { class: 'row' },
          '每',
          h('select', { class: 'select', 'aria-label': '每幾分鐘', onchange: (e) => { rep.everyMinutes = Number(e.target.value); changed(); } },
            INTERVAL_CHOICES.map((m) => h('option', { value: m, selected: rep.everyMinutes === m }, `${m} 分鐘`))),
          '一次'),
        h('label', { class: 'check' }, h('input', { type: 'checkbox', checked: rep.workdaysOnly, onchange: (e) => { rep.workdaysOnly = e.target.checked; changed(); } }), '只在上班日'));
    }
    return null;
  })();

  const deleteBtn = editor.isNew ? null : h('button', {
    class: 'btn btn-danger',
    onclick: async () => {
      if (!await confirmDialog({ title: `刪除「${r.title}」？`, confirm: '刪除' })) return;
      state.file.reminders = state.file.reminders.filter((x) => x.id !== r.id);
      await saveReminders();
      closeEditor();
      toast('已刪除');
      render();
    },
  }, icon('trash-2'), '刪除');

  // 選了切換鈕整個抽屜會重畫：記住捲到哪，畫完捲回去，不然會跳回最上面。
  const scrolled = drawer.querySelector('.drawer-body')?.scrollTop ?? 0;
  drawer.replaceChildren(
    h('div', { class: 'drawer-head' },
      h('h2', {}, editor.isNew ? '新增提醒' : '編輯提醒'),
      h('button', { class: 'btn btn-ghost btn-small', 'aria-label': '關閉', onclick: closeEditor }, icon('x'))),
    h('div', { class: 'drawer-body' },
      editor.isNew ? h('div', { class: 'field' }, h('span', { class: 'field-label' }, '常用'),
        h('div', { class: 'row' }, TEMPLATES.map((t) => h('button', { type: 'button', class: 'btn btn-secondary btn-small', onclick: () => {
          r.title = t.title;
          r.time = TEMPLATE_HOURS[0];
          r.repeat = { kind: 'interval', everyMinutes: t.everyMinutes, until: TEMPLATE_HOURS[1], workdaysOnly: true };
          r.style = 'notice';
          changed();
        } }, t.label)))) : null,
      field('提醒內容', h('input', { id: 'title', class: 'input', placeholder: '例：喝水、繳卡費', value: r.title, maxlength: 60,
        oninput: (e) => { r.title = e.target.value; document.getElementById('save-btn').disabled = !editorValid(r); } }), 'title'),
      r.repeat.kind === 'interval' ? null : field('時間', h('input', { id: 'time', class: 'input input-time', type: 'time', value: r.time, onchange: (e) => { r.time = e.target.value; edited(); } }), 'time'),
      h('div', { class: 'field' }, h('span', { class: 'field-label' }, '重複'),
        segmented(REPEAT_KINDS, r.repeat.kind, (k) => { r.repeat = repeatDefaults(k, r); changed(); })),
      repeatExtra,
      usesHolidayPolicy(r) ? h('div', { class: 'field' }, h('span', { class: 'field-label' }, '遇到假日'),
        segmented(HOLIDAY_POLICIES, r.holiday, (p) => { r.holiday = p; changed(); })) : null,
      h('div', { class: 'field' }, h('span', { class: 'field-label' }, '跳出方式'),
        segmented(STYLE_CHOICES, r.style || 'confirm', (s) => { r.style = s; changed(); })),
      h('div', { class: 'field' }, h('span', { class: 'field-label' }, '接下來'), h('div', { class: 'preview', id: 'preview' }))),
    h('div', { class: 'drawer-foot' },
      deleteBtn,
      h('span', { class: 'spacer' }),
      h('button', { class: 'btn btn-ghost', onclick: closeEditor }, '取消'),
      h('button', { id: 'save-btn', class: 'btn btn-primary', disabled: !editorValid(r), onclick: async () => {
        r.title = r.title.trim();
        const i = state.file.reminders.findIndex((x) => x.id === r.id);
        if (i >= 0) state.file.reminders[i] = r; else state.file.reminders.push(r);
        await saveReminders();
        closeEditor();
        toast('已儲存');
        render();
      } }, icon('check'), '儲存')));
  drawPreview();
  drawer.querySelector('.drawer-body').scrollTop = scrolled;
}

function drawPreview() {
  const box = document.getElementById('preview');
  if (!box || !editor) return;
  if (!editor.preview.length) {
    box.replaceChildren(h('div', { class: 'preview-row' }, h('span', { class: 'when' }, '不會再響')));
    return;
  }
  box.replaceChildren(...editor.preview.map((item) => {
    if (item.kind === 'skipped') {
      return h('div', { class: 'preview-row skipped' }, h('span', { class: 'when' }, shortDate(item.date)), h('span', { class: 'tag' }, item.note ? `${item.note} · 跳過` : '假日 · 跳過'));
    }
    return h('div', { class: 'preview-row' },
      h('span', { class: 'when' }, friendlyWhen(item.at)),
      item.movedFrom ? h('span', { class: 'tag tag-accent' }, `${item.note || '假日'} · 原本 ${shortDate(item.movedFrom)}`) : null);
  }));
}

// ---------- 頁面：桌寵 ----------

function currentPet() {
  return state.pets.find((x) => x.id === state.config?.pet) || state.pets[0];
}

function currentPetImage() {
  const p = currentPet();
  return p ? p.image : '';
}

/** 側欄上方：現在這隻桌寵的大頭照與名字。 */
function updateBrand() {
  const p = currentPet();
  document.getElementById('brand-pet').src = p ? p.image : '';
  document.getElementById('brand-name').textContent = p ? p.name : '柚伴';
}

/** 現在這隻和牠的設定；換成別隻在圖鑑頁（`renderGallery`）。 */
function renderPets(page) {
  const p = currentPet();
  page.append(h('div', { class: 'page-head' }, h('h1', {}, '桌寵')));
  if (p) {
    page.append(subSection('現在這隻', h('div', { class: 'card current-pet' },
      h('div', { class: 'current-pet-look' },
        h('span', { class: 'stage' }, h('img', { src: p.image, alt: '' })),
        p.days ? h('span', { class: 'days' }, icon('heart'), `陪你 ${p.days} 天`) : null),
      h('div', { class: 'current-pet-set' },
        settingRow('名字', petNameInput()),
        settingRow('大小', segmented(state.sizes.map((s, i) => [s, SIZE_LABELS[i]]), state.config.sizeDip, async (s) => { state.config.sizeDip = s; await saveConfig(); render(); })),
        h('div', { class: 'current-pet-switch' }, h('button', { class: 'btn btn-primary', onclick: () => go('gallery') }, icon('book'), '換一隻'))))));
  }
  page.append(...renderBehavior());
}

// ---------- 頁面：圖鑑 ----------

/** 換成這隻；動作圖還沒下載的先下載，失敗就留在原本那隻。 */
async function pickPet(p) {
  if (p.id === state.config.pet || state.downloading) return;
  if (p.download) {
    state.downloading = p.id;
    render();
    try {
      await invoke('download_pet', { id: p.id });
      await reloadPets();
    } catch {
      toastError('下載失敗，請確認網路後再試');
      return;
    } finally {
      state.downloading = null;
      render();
    }
  }
  state.config.pet = p.id;
  await saveConfig();
  updateBrand();
  toast(`已換成 ${p.name}`);
  render();
}

const PET_FILTERS = {
  all: { label: '全部', test: () => true, empty: '還沒有桌寵' },
  ready: { label: '已下載', test: (p) => !p.download, empty: '還沒有下載好的桌寵' },
  mine: { label: '我做的', test: (p) => p.editable, empty: '還沒有自己做的桌寵' },
};

/** 圖鑑要列的：照名字排，打開這一頁時用著的那隻排最前面（換了一隻不會馬上重排，卡片不會從滑鼠底下跑掉）。 */
function galleryPets() {
  const { query, filter, first } = state.gallery;
  const q = query.trim().toLowerCase();
  return state.pets
    .filter((p) => PET_FILTERS[filter].test(p) && [p.name, p.species].some((n) => n.toLowerCase().includes(q)))
    .sort((a, b) => (b.id === first) - (a.id === first) || a.name.localeCompare(b.name, 'zh-Hant', { numeric: true }));
}

function petCard(p) {
  const current = p.id === state.config.pet;
  const busy = state.downloading === p.id;
  const more = [
    p.editable && ['play', '編輯動作', () => openPetEdit(p.id)],
    p.removable && ['trash-2', '刪除下載的圖', () => removeDownload(p)],
  ].filter(Boolean);
  let badge = null;
  if (current) badge = h('span', { class: 'badge', role: 'img', 'aria-label': '使用中', title: '使用中' }, icon('check'));
  else if (p.download) badge = h('span', { class: 'badge badge-download', role: 'img', 'aria-label': busy ? '下載中' : '還沒下載', title: busy ? '下載中' : '還沒下載，點了就會下載' }, icon('download'));
  return h('div', { class: 'pet-cell' },
    h('button', { class: 'pet-card', 'aria-pressed': String(current), 'aria-busy': String(busy), onclick: () => pickPet(p) },
      badge,
      h('span', { class: 'stage' }, h('img', { src: p.image, alt: '' })),
      h('span', { class: 'pet-name' }, p.name),
      busy ? h('span', { class: 'days' }, '下載中…') : p.days ? h('span', { class: 'days' }, icon('heart'), `陪你 ${p.days} 天`) : null),
    more.length ? menuButton(`${p.name}：更多`, 'ellipsis', more, { iconOnly: true }) : null);
}

function renderGallery(page) {
  page.append(h('div', { class: 'page-head' },
    h('h1', {}, '圖鑑', h('span', { class: 'head-count' }, `${state.pets.length} 隻`)),
    menuButton('新增桌寵', 'plus', [
      ['plus', '用圖片新增', openNewPet],
      ['download', '下載給 AI 的製作包', saveAiKit],
      ['link', '複製製作包的連結', copyKitLink],
      ['folder-open', '打開桌寵資料夾', () => invoke('open_pets_dir')],
    ], { cls: 'btn-secondary' })));
  const grid = h('div', { class: 'pet-grid' });
  const draw = () => {
    closeOpenMenu?.(false);
    const list = galleryPets();
    grid.replaceChildren(...(list.length ? list.map(petCard)
      : [h('p', { class: 'pet-none' }, state.gallery.query.trim() ? '找不到，換個名字試試' : PET_FILTERS[state.gallery.filter].empty)]));
  };
  const search = (e) => {
    // 注音還沒選字時先不找，不然清單會一直閃成空的。
    if (e.isComposing) return;
    state.gallery.query = e.target.value;
    draw();
  };
  page.append(
    h('div', { class: 'gallery-bar' },
      h('input', { class: 'input', type: 'search', 'aria-label': '找桌寵', placeholder: '找桌寵', value: state.gallery.query, oninput: search, oncompositionend: search }),
      segmented(Object.entries(PET_FILTERS).map(([k, f]) => [k, f.label]), state.gallery.filter, (k) => { state.gallery.filter = k; render(); })),
    grid);
  draw();
}

/** 下載給 AI 的製作包（規範、提示詞、範例、檢查工具），存到「下載」資料夾。 */
async function saveAiKit() {
  if (state.kitDownloading) { toast('製作包還在下載'); return; }
  state.kitDownloading = true;
  toast('正在下載製作包…');
  try {
    await invoke('save_ai_kit');
    toast('製作包已存到「下載」，跟角色圖一起交給 AI');
  } catch {
    toastError('下載失敗，請確認網路後再試');
  } finally {
    state.kitDownloading = false;
  }
}

/** 有的 AI 給連結就會自己下載，不用先存到電腦。 */
async function copyKitLink() {
  await navigator.clipboard.writeText(await invoke('ai_kit_url'));
  toast('已複製製作包的連結，可以貼給 AI');
}

/** 刪掉下載的內建桌寵（卡片留著，變回「下載」）；正在用的那隻先換回預設那隻。 */
async function removeDownload(p) {
  if (!await confirmDialog({ title: `刪除「${p.name}」？`, detail: '要用的時候再下載就好', confirm: '刪除' })) return;
  if (state.config.pet === p.id) {
    state.config.pet = state.defaultPet;
    await saveConfig();
  }
  try {
    await invoke('remove_pet_download', { id: p.id });
  } catch (err) {
    toastError(`刪不掉：${err}`);
    return;
  }
  await reloadPets();
  toast(`已刪除 ${p.name}`);
  render();
}

/** 讀使用者選的（或拖進來的）圖，交給後端整理。 */
function readImage(file) {
  return new Promise((resolve, reject) => {
    if (!file || !file.type.startsWith('image/')) { reject(new Error('請選一張圖片')); return; }
    const reader = new FileReader();
    reader.onload = () => resolve(reader.result);
    reader.onerror = () => reject(reader.error);
    reader.readAsDataURL(file);
  });
}

/** 一塊可以點、也可以把圖拖進來的區域；`multiple` = 一次可以給好幾張，`onFiles` 收到的是陣列。 */
function imageDrop(cls, content, onFiles, multiple = false) {
  const input = h('input', { type: 'file', accept: 'image/*', hidden: true, multiple, onchange: (e) => { if (e.target.files.length) onFiles([...e.target.files]); } });
  const hasFiles = (e) => [...(e.dataTransfer?.types || [])].includes('Files');
  return h('label', {
    class: cls,
    ondragover: (e) => { if (!hasFiles(e)) return; e.preventDefault(); e.currentTarget.classList.add('dragging'); },
    ondragleave: (e) => e.currentTarget.classList.remove('dragging'),
    ondrop: (e) => {
      if (!hasFiles(e)) return;
      e.preventDefault();
      e.currentTarget.classList.remove('dragging');
      const files = [...e.dataTransfer.files];
      if (files.length) onFiles(multiple ? files : files.slice(0, 1));
    },
  }, input, ...content);
}

// ---------- 小動畫：照實際速度一直播 ----------

let players = [];
const playerStart = performance.now();

/** 一個會自己播的小圖；只有一張就停在那張。 */
function player(frames, fps, cls) {
  const img = h('img', { class: cls, src: frames[0] || '', alt: '' });
  if (frames.length > 1) players.push({ img, frames, fps });
  return img;
}

function tickPlayers() {
  // 畫面重畫後舊的小圖已經不在頁面上，順手丟掉，清單不會越積越長。
  players = players.filter((p) => p.img.isConnected);
  const t = (performance.now() - playerStart) / 1000;
  for (const p of players) {
    const src = p.frames[Math.floor(t * p.fps) % p.frames.length];
    if (p.img.getAttribute('src') !== src) p.img.src = src;
  }
}

function openDrawer(build) {
  editor = { pet: true };
  document.getElementById('drawer-backdrop').hidden = false;
  const drawer = document.getElementById('drawer');
  drawer.setAttribute('aria-hidden', 'false');
  build(drawer);
  // 下一格才滑出來：這之間被關掉（例：一打開就出錯）就不要再打開。
  const mine = editor;
  requestAnimationFrame(() => { if (editor === mine) drawer.classList.add('open'); });
}

async function reloadPets() {
  state.pets = await invoke('list_pets');
  updateBrand();
}

function openNewPet() {
  const draft = { data: null, preview: null, name: '', busy: false };
  openDrawer((drawer) => {
    const draw = () => {
      const ready = draft.preview && draft.name.trim() && !draft.busy;
      const pick = async ([file]) => {
        draft.busy = true;
        draw();
        try {
          draft.data = await readImage(file);
          draft.preview = await invoke('import_preview', { data: draft.data });
        } catch (err) {
          toastError(String(err.message || err));
        }
        draft.busy = false;
        draw();
        drawer.querySelector('#pet-name')?.focus();
      };
      drawer.replaceChildren(
        h('div', { class: 'drawer-head' },
          h('h2', {}, '新增桌寵'),
          h('button', { class: 'btn btn-ghost btn-small', 'aria-label': '關閉', onclick: closeEditor }, icon('x'))),
        h('div', { class: 'drawer-body' },
          draft.preview
            ? h('div', { class: 'new-pet-preview' },
              h('span', { class: 'stage big' }, Object.assign(player(draft.preview, 4), { alt: '整理好的桌寵' })),
              draft.preview.length > 1 ? h('div', { class: 'piece-strip' }, draft.preview.map((src) => h('img', { src, alt: '' }))) : null,
              imageDrop('btn btn-secondary btn-small', [icon('folder-open'), '換一張'], pick))
            : imageDrop(`drop-zone${draft.busy ? ' busy' : ''}`, [
              h('span', { class: 'drop-icon' }, icon('plus')),
              h('span', { class: 'drop-title' }, draft.busy ? '整理中…' : '把圖拖進來，或點這裡選一張'),
            ], pick),
          draft.preview ? field('名字', h('input', { id: 'pet-name', class: 'input', placeholder: '例：小白', maxlength: NAME_MAX, value: draft.name,
            oninput: (e) => { draft.name = e.target.value; drawer.querySelector('#create-pet').disabled = !(draft.preview && draft.name.trim()); } }), 'pet-name') : null),
        h('div', { class: 'drawer-foot' },
          h('span', { class: 'spacer' }),
          h('button', { class: 'btn btn-ghost', onclick: closeEditor }, '取消'),
          h('button', { id: 'create-pet', class: 'btn btn-primary', disabled: !ready, onclick: async () => {
            try {
              const id = await invoke('create_pet', { name: draft.name.trim(), data: draft.data });
              state.config.pet = id;
              await saveConfig();
              await reloadPets();
              closeEditor();
              toast(`已換成 ${draft.name.trim()}`);
              await openPetEdit(id);
            } catch (err) {
              toastError(String(err));
            }
          } }, icon('check'), '完成')));
    };
    draw();
  });
}

// ---------- 頁面：動作編輯 ----------

async function openPetEdit(id) {
  const states = Object.keys(ACTIONS);
  const [actions, examples] = await Promise.all([
    invoke('pet_actions', { id }),
    Promise.all(states.map((s) => invoke('example_frames', { state: s }))),
  ]);
  state.edit = { id, actions, examples: Object.fromEntries(states.map((s, i) => [s, examples[i]])), prompt: null, busy: null };
  state.page = 'pet-edit';
  render();
  document.getElementById('page').parentElement.scrollTop = 0;
}

/** 改完圖：更新畫面；正在用這隻的話叫桌寵重新載入，馬上在桌面上看到。 */
async function applyActions(promise, s) {
  const e = state.edit;
  try {
    e.actions = await promise;
    if (state.config.pet === e.id && state.coreRunning) await invoke('send_core', { command: { cmd: 'switchPet', id: e.id } });
    if (s === 'idle') await reloadPets();
  } catch (err) {
    toastError(String(err.message || err));
  }
  e.busy = null;
  render();
}

function renderPetEdit(page) {
  const e = state.edit;
  const pet = state.pets.find((p) => p.id === e.id);
  if (!pet) { state.page = 'gallery'; renderGallery(page); return; }
  page.append(h('div', { class: 'page-head' },
    h('div', { class: 'row' },
      h('button', { class: 'btn btn-ghost btn-small', onclick: () => go('gallery') }, icon('chevron-left'), '圖鑑'),
      h('h1', {}, pet.name)),
    h('button', { class: 'btn btn-danger btn-small', onclick: async () => {
      if (!await confirmDialog({ title: `刪除「${pet.name}」？`, detail: '牠的動作圖也會一起刪掉，刪了就救不回來', confirm: '刪除' })) return;
      try {
        await invoke('delete_pet', { id: pet.id });
      } catch (err) {
        toastError(`刪不掉：${err}`);
        return;
      }
      if (state.config.pet === pet.id) state.config.pet = state.pets.find((p) => p.id !== pet.id && !p.download)?.id || state.config.pet;
      if (state.config.petNames) delete state.config.petNames[pet.id];
      await saveConfig();
      await reloadPets();
      toast(`已刪除 ${pet.name}`);
      go('gallery');
    } }, icon('trash-2'), '刪除這隻')));
  for (const group of ACTION_GROUPS) {
    page.append(h('section', { class: 'section' },
      h('h2', {}, group.title),
      h('div', { class: 'card action-list' }, group.items.map(actionRow))));
  }
}

function actionRow(s) {
  const e = state.edit;
  const a = ACTIONS[s];
  const fps = e.actions.fps[s];
  const base = e.actions.defaultFps[s];
  const groups = e.actions.groups.filter((g) => g.state === s);
  if (!groups.length) groups.push({ state: s, variant: DEFAULT_VARIANT, frames: [] });
  const example = e.examples[s] || [];
  const hasAnimation = groups.some((g) => g.frames.length > 1);
  const speed = Math.abs(fps - base) < 0.01 ? 'normal' : fps < base ? 'slow' : 'fast';
  const nextVariant = String(groups.length + 1);
  return h('div', { class: 'action', id: `action-${s}` },
    h('div', { class: 'action-head' },
      h('div', { class: 'action-name' }, h('div', { class: 'action-title' }, a.label), h('div', { class: 'action-hint' }, a.hint)),
      hasAnimation ? h('div', { class: 'action-speed' }, segmented(SPEEDS.map(([k, label]) => [k, label]), speed, (k) => {
        const mul = SPEEDS.find(([key]) => key === k)[2];
        applyActions(invoke('set_action_speed', { id: e.id, state: s, fps: k === 'normal' ? null : Math.round(base * mul * 10) / 10 }));
      })) : null,
      h('button', { class: `btn btn-ghost btn-small${e.prompt === s ? ' active' : ''}`, onclick: () => { e.prompt = e.prompt === s ? null : s; render(); } }, icon('copy'), '給 AI 的提示詞')),
    e.prompt === s ? promptPanel(s, example) : null,
    groups.map((g, gi) => actionGroup(s, g, gi, groups.length, fps, example)),
    s === 'idle' ? imageDrop('btn btn-ghost btn-small add-group', [icon('plus'), '再加一組待機'], (files) => addFrames(s, nextVariant, files), true) : null);
}

function actionGroup(s, g, gi, count, fps, example) {
  const e = state.edit;
  const busy = e.busy === `${s}:${g.variant}`;
  const thumbs = g.frames.map((src, i) => h('div', {
    class: 'thumb',
    draggable: 'true',
    title: `第 ${i + 1} 張`,
    ondragstart: (ev) => ev.dataTransfer.setData('text/x-frame', `${g.variant}:${i}`),
    ondragover: (ev) => { if ([...ev.dataTransfer.types].includes('text/x-frame')) { ev.preventDefault(); ev.currentTarget.classList.add('drop-before'); } },
    ondragleave: (ev) => ev.currentTarget.classList.remove('drop-before'),
    ondrop: (ev) => {
      const [variant, from] = ev.dataTransfer.getData('text/x-frame').split(':');
      if (variant !== g.variant) return;
      ev.preventDefault();
      if (Number(from) !== i) applyActions(invoke('move_frame', { id: e.id, state: s, variant: g.variant, from: Number(from), to: i }), s);
    },
  },
  h('span', { class: 'thumb-no' }, i + 1),
  h('img', { src, alt: '' }),
  h('button', { class: 'thumb-remove', 'aria-label': `刪掉第 ${i + 1} 張`, onclick: () => applyActions(invoke('remove_frame', { id: e.id, state: s, variant: g.variant, index: i }), s) }, icon('x'))));
  return h('div', { class: 'action-group' },
    h('div', { class: 'compare' },
      // 範例只放在第一組旁邊；其他組留同寬的空位，你的圖才會對齊。
      gi === 0
        ? h('div', { class: 'compare-cell' }, example.length ? player(example, fps, 'compare-img') : h('span', { class: 'compare-empty' }), h('span', { class: 'compare-label' }, '範例'))
        : h('div', { class: 'compare-cell spacer' }),
      h('div', { class: `compare-cell mine${g.frames.length ? '' : ' empty'}` },
        g.frames.length ? player(g.frames, fps, 'compare-img') : h('span', { class: 'compare-empty' }, icon('plus')),
        h('span', { class: 'compare-label' }, count > 1 ? `第 ${gi + 1} 組` : '你的'))),
    h('div', { class: 'strip' },
      thumbs,
      imageDrop(`thumb add${busy ? ' busy' : ''}`, [icon('plus'), h('span', {}, busy ? '整理中…' : '加圖')], (files) => addFrames(s, g.variant, files), true)));
}

async function addFrames(s, variant, files) {
  const e = state.edit;
  e.busy = `${s}:${variant}`;
  render();
  try {
    const images = await Promise.all(files.map(readImage));
    await applyActions(invoke('add_frames', { id: e.id, state: s, variant, images }), s);
  } catch (err) {
    e.busy = null;
    toastError(String(err.message || err));
    render();
  }
}

function promptPanel(s, example) {
  const text = actionPrompt(s);
  return h('div', { class: 'prompt-panel' },
    h('pre', { class: 'prompt-text' }, text),
    h('div', { class: 'row' },
      h('button', { class: 'btn btn-primary btn-small', onclick: async () => { await navigator.clipboard.writeText(text); toast('已複製提示詞'); } }, icon('copy'), '複製提示詞'),
      example.length ? h('button', { class: 'btn btn-secondary btn-small', onclick: () => invoke('save_example', { state: s, label: ACTIONS[s].label }).then(() => toast('範例圖已存到「下載」')).catch((err) => toastError(String(err))) }, icon('download'), '下載範例圖') : null));
}

/** 活動範圍選了「只在範圍內」或「避開這些地方」時，底下列出畫好的框。框由核心在螢幕上畫，畫好寫進設定檔。 */
/** 叫核心在桌面上框出一個範圍（`blink` = 先閃幾下）；不帶範圍 = 收掉。核心沒在跑就算了。 */
function previewArea(kind, area, blink = false) {
  invoke('send_core', { command: area ? { cmd: 'previewArea', kind, area, blink } : { cmd: 'previewArea' } }).catch(() => {});
}

function areaRows() {
  const draw = (kind) => invoke('send_core', { command: { cmd: 'drawArea', kind } });
  const size = (a) => h('span', { class: 'tag' }, `${a.right - a.left} × ${a.bottom - a.top}`);
  const drawButton = (kind, glyph, label) => h('button', { class: 'btn btn-secondary btn-small', disabled: !state.coreRunning, onclick: () => draw(kind) }, icon(glyph), label);
  // 滑鼠移到某個範圍那一列：桌面上框出那塊範圍、先閃幾下（一眼找得到在哪），移開就收掉；點那一列（按鈕以外）再閃一輪。
  // 標題前的小方塊長得跟桌面上的框一樣，滑過時整列染同一個顏色（`.area-row`）。
  const swatch = () => h('span', { class: 'area-swatch' });
  const preview = (row, kind, area) => {
    row.classList.add('area-row', `area-${kind}`);
    row.querySelector('.setting-title').prepend(swatch());
    row.addEventListener('mouseenter', () => previewArea(kind, area, true));
    row.addEventListener('mouseleave', () => previewArea());
    row.addEventListener('click', (e) => { if (!e.target.closest('button')) previewArea(kind, area, true); });
    return row;
  };
  if (state.config.roam === 'inside') {
    const a = state.config.allowedArea;
    const row = settingRow('範圍', h('div', { class: 'row' }, a ? size(a) : null, a ? drawButton('allowed', 'rotate-ccw', '重畫') : drawButton('allowed', 'plus', '畫範圍')));
    return [a ? preview(row, 'allowed', a) : row];
  }
  if (state.config.roam === 'avoid') {
    const remove = async (i) => { previewArea(); state.config.forbiddenAreas.splice(i, 1); await saveConfig(); render(); };
    return [
      ...state.config.forbiddenAreas.map((a, i) => preview(settingRow(`禁止範圍 ${i + 1}`, h('div', { class: 'row' }, size(a),
        h('button', { class: 'btn btn-danger btn-small', 'aria-label': `刪除禁止範圍 ${i + 1}`, onclick: () => remove(i) }, icon('trash-2'), '刪除'))), 'forbidden', a)),
      settingRow('', drawButton('forbidden', 'plus', '新增禁止範圍')),
    ];
  }
  return [];
}

/** 現在這隻的名字；清空就回到桌寵包自己的名字（顯示成 placeholder）。 */
function petNameInput() {
  const p = currentPet();
  return h('input', { class: 'input input-name', 'aria-label': '名字', maxlength: NAME_MAX, placeholder: p.species, value: state.config.petNames?.[p.id] || '',
    onchange: async (e) => {
      const names = { ...state.config.petNames };
      const name = e.target.value.trim();
      if (name) names[p.id] = name;
      else delete names[p.id];
      state.config.petNames = names;
      await saveConfig();
      await reloadPets();
      render();
    } });
}

/** 牠怎麼叫你（打招呼、歡迎回來時用）；空的就不叫名字。 */
function userNameInput() {
  return h('input', { class: 'input input-name', 'aria-label': '怎麼叫你', maxlength: NAME_MAX, placeholder: '例：小明', value: state.config.userName || '',
    onchange: async (e) => {
      state.config.userName = e.target.value.trim();
      e.target.value = state.config.userName;
      await saveConfig();
    } });
}

function renderBehavior() {
  const set = async (key, value) => { state.config[key] = value; await saveConfig(); render(); };
  const L = state.unblockLabels;
  return [
    subSection('個性', h('div', { class: 'card' },
      settingRow('怎麼叫你', userNameInput()),
      settingRow('講話', segmented(TALK_CHOICES, state.config.talk, (v) => set('talk', v))))),
    subSection('活動', h('div', { class: 'card' },
      settingRow('活動範圍', segmented(ROAM_CHOICES, state.config.roam, (v) => set('roam', v))),
      areaRows(),
      settingRow('站到視窗上', configSwitch('standOnWindows', '站到視窗上')),
      settingRow('沒碰電腦多久就睡覺', segmented(SLEEP_CHOICES, state.config.sleepAfterSecs, (v) => set('sleepAfterSecs', v))),
      settingRow('全螢幕時躲起來', configSwitch('hideInFullscreen', '全螢幕時躲起來')))),
    // 跟右鍵選單「不擋路」那一層同名、同順序。
    subSection(L.title, h('div', { class: 'card' },
      settingRow(L.clickThrough, configSwitch('clickThrough', L.clickThrough), state.clickThroughHint),
      settingRow(L.opacity, segmented(state.petOpacityChoices, state.config.petOpacity, (v) => set('petOpacity', v))),
      settingRow(L.activity, segmented(state.activityChoices, state.config.activity, (v) => set('activity', v))))),
  ];
}

// ---------- 頁面：視窗歸位 ----------

async function refreshWindows() {
  state.windows = await invoke('window_layout');
}

function renderWindows(page) {
  if (featureOff(page, 'windowRestore')) return;
  const act = async (cmd, done) => {
    await invoke('send_core', { command: { cmd } });
    toast(done);
  };
  page.append(h('div', { class: 'page-head' },
    featureTitle('windowRestore'),
    h('div', { class: 'row' },
      h('button', { class: 'btn btn-secondary', disabled: !state.coreRunning, onclick: () => act('restoreLayout', '已恢復') }, icon('window-return'), '恢復位置'),
      h('button', { class: 'btn btn-primary', disabled: !state.coreRunning, onclick: () => act('saveLayout', '已記住目前位置') }, icon('window-pin'), '記住目前位置'))));
  page.append(subSection('記住的視窗', state.windows.length
    ? h('div', { class: 'card list' }, state.windows.map((w) => h('div', { class: 'list-row clickable', onclick: () => openWindowEdit(w) },
      h('div', { class: 'row-main' },
        h('div', { class: 'row-title' }, w.title),
        h('div', { class: 'row-meta' }, w.exe)),
      h('span', { class: 'tag' }, `${w.left}, ${w.top}　${w.width} × ${w.height}`))))
    : h('div', { class: 'card empty' },
      h('img', { src: currentPetImage(), alt: '' }),
      h('div', { class: 'empty-title' }, '還沒有記住任何視窗'))));
  page.append(subSection('通知', h('div', { class: 'card' },
    settingRow('記住新視窗時說一聲', configSwitch('announceNewWindows', '記住新視窗時說一聲')),
    settingRow('自動搬回時跳通知', configSwitch('announceRestore', '自動搬回時跳通知')))));
}

/** 直接打數字改一個視窗記下的位置，套用時馬上把視窗搬過去。 */
function openWindowEdit(w) {
  const draft = { left: w.left, top: w.top, width: w.width, height: w.height };
  const valid = () => Object.values(draft).every(Number.isInteger) && draft.width > 0 && draft.height > 0;
  openDrawer((drawer) => {
    const num = (key, label, min) => field(label, h('input', { id: `win-${key}`, class: 'input', type: 'number', step: 1, min, value: draft[key],
      oninput: (e) => { draft[key] = e.target.valueAsNumber; drawer.querySelector('#apply-window').disabled = !valid() || !state.coreRunning; } }), `win-${key}`);
    drawer.replaceChildren(
      h('div', { class: 'drawer-head' },
        h('h2', {}, '編輯位置'),
        h('button', { class: 'btn btn-ghost btn-small', 'aria-label': '關閉', onclick: closeEditor }, icon('x'))),
      h('div', { class: 'drawer-body' },
        h('div', { class: 'window-edit-name' }, h('div', { class: 'row-title' }, w.title), h('div', { class: 'row-meta' }, w.exe)),
        h('div', { class: 'field-pair' }, num('left', 'X'), num('top', 'Y')),
        h('div', { class: 'field-pair' }, num('width', '寬', 1), num('height', '高', 1))),
      h('div', { class: 'drawer-foot' },
        h('span', { class: 'spacer' }),
        h('button', { class: 'btn btn-ghost', onclick: closeEditor }, '取消'),
        h('button', { id: 'apply-window', class: 'btn btn-primary', disabled: !state.coreRunning, onclick: async () => {
          await invoke('send_core', { command: { cmd: 'editWindow', id: w.id, ...draft } });
          closeEditor();
          toast('已套用');
        } }, icon('check'), '套用')));
    setTimeout(() => drawer.querySelector('#win-left')?.focus(), 50);
  });
}

// ---------- 頁面：工作區 ----------

/** 右鍵選單「新增工作區…」叫來的頁名（`petcore` 的 `workspace_module::SETTINGS_PAGE_ADD`）：工作區頁，並打開「存下目前的視窗」。 */
const ADD_WORKSPACE_PAGE = 'add-workspace';
const RESUME_CHOICES = [['latest', '最後那場'], ['pinned', '固定一場'], ['new', '開新的']];
/** 手動新增的一項先放的位置，存下之前可以改、也可以按「用它現在的位置」。 */
const NEW_ITEM_RECT = { left: 100, top: 100, width: 1200, height: 800 };
const DEFAULT_SHELL = 'powershell.exe';
const SHELL_CHOICES = [['powershell.exe', 'PowerShell'], ['pwsh.exe', 'PowerShell 7'], ['cmd.exe', '命令提示字元']];
const KIND_ICON = { app: 'app-window', claude: 'message-dots', shell: 'terminal' };
/** 「新增」選單裡的三種，照這個順序。 */
const ITEM_KINDS = [['app', '程式'], ['claude', 'Claude'], ['shell', '命令列']];
/** 選單跟按鈕之間留多少（像素）。 */
const MENU_GAP_PX = 6;
/** 檔案總管：參數是資料夾、分頁可以放進另一個檔案總管視窗。 */
const EXPLORER_EXE = 'explorer.exe';
/** 對話清單上的編號只顯示前幾碼（沒有標題的對話用它認）。 */
const SESSION_ID_SHOWN = 8;
/** 一次刪好幾項時，確認框列出前幾項的名字。 */
const CONFIRM_NAMES_SHOWN = 3;

const newId = () => (crypto.randomUUID && crypto.randomUUID()) || `${Date.now()}${Math.random()}`;

/** 改一套工作區之前照 id 拿現在這份：核心寫記錄檔時畫面會整份重讀（`RELOADERS.workspaces`，掃視窗時就會），
 * 抽屜或確認框開著的時候手上那份已經不是存檔會存的那份，改它等於沒改。被刪掉了是 `undefined`。 */
const liveWorkspace = (ws) => state.workspaces.list.find((w) => w.id === ws.id);
/** 要改的那套已經不在了（別的地方刪掉）：關掉抽屜說一聲。 */
function workspaceGone() {
  closeEditor();
  render();
  toastError('這個工作區已經刪掉了');
}

/** 工作區沒取名時叫「工作區 1」「工作區 2」…，用還沒被用掉的最小號碼。不叫「新增工作區」：跟右鍵選單的「新增工作區…」分不出來。
 * `self` 是正在改名的那套（不算重複）。 */
function unnamedWorkspace(self = null) {
  const taken = new Set(state.workspaces.list.filter((w) => w.id !== self?.id).map((w) => w.name));
  const name = (n) => `工作區 ${n}`;
  let n = 1;
  while (taken.has(name(n))) n += 1;
  return name(n);
}
const baseName = (p) => (p || '').replace(/[\\/]+$/, '').split(/[\\/]/).pop() || p;
const sameFolder = (a, b) => (a || '').replace(/[\\/]+$/, '').toLowerCase() === (b || '').replace(/[\\/]+$/, '').toLowerCase();
const sessionLabel = (s) => s.title || s.id.slice(0, SESSION_ID_SHOWN);

async function refreshWorkspaces() {
  [state.workspaces, state.workspaceHints] = await Promise.all([invoke('load_workspaces'), invoke('workspace_hints')]);
  loadWorkspaceIcons();
}

async function saveWorkspaces() {
  await invoke('save_workspaces', { list: state.workspaces });
  state.workspaceHints = await invoke('workspace_hints');
  loadWorkspaceIcons();
}

/** 停在工作區頁時讓「5 分鐘前」跟著走。只換字、不重畫：重畫會收掉正打開的選單。 */
async function refreshSavedLabels() {
  if (state.page !== 'workspaces') return;
  const { saved } = await invoke('workspace_hints');
  state.workspaceHints.saved = saved;
  for (const el of document.querySelectorAll('.ws-saved')) el.textContent = saved[el.dataset.workspace] ?? '';
}

/** 讀好了再重畫，不擋著頁面（第一次讀要從每支程式拿圖示）。 */
async function loadWorkspaceIcons() {
  const items = state.workspaces.list.flatMap((w) => w.items);
  Object.assign(state.workspaceIcons, await invoke('workspace_icons', { items }));
  render();
}

function itemIcon(item) {
  const src = state.workspaceIcons[item.id];
  return src
    ? h('span', { class: 'row-dot app-icon' }, h('img', { src, alt: '' }))
    : h('span', { class: 'row-dot' }, icon(KIND_ICON[item.kind]));
}

/** Claude 與命令列開在終端機裡，可以當別項的分頁。 */
const isTerminal = (item) => item.kind === 'claude' || item.kind === 'shell';
/** 開了資料夾的檔案總管，可以當別的檔案總管的分頁（同 `Item::is_folder_window`）。 */
const isFolderWindow = (item) => item.kind === 'app' && baseName(item.exe).toLowerCase() === EXPLORER_EXE && !!item.args?.trim();
/** 能互相當分頁的是哪一種：終端機裡的、檔案總管；其他程式沒有分頁。 */
const tabFamily = (item) => (isTerminal(item) ? 'terminal' : isFolderWindow(item) ? 'folder' : null);
/** 分頁所屬的視窗還在這套裡、而且是同一種才算分頁（不然核心會讓它自己開一個視窗）。 */
const isTab = (ws, item) => !!tabFamily(item) && !!item.tabOf && ws.items.some((i) => i.id === item.tabOf && tabFamily(i) === tabFamily(item) && !i.tabOf);

/** 清單上分頁排在它的視窗正下方（存檔裡的順序不動）。 */
function displayOrder(ws) {
  const out = [];
  for (const item of ws.items) {
    if (isTab(ws, item)) continue;
    out.push(item, ...ws.items.filter((t) => t.tabOf === item.id && isTab(ws, t)));
  }
  return out;
}

function itemMeta(item) {
  if (item.kind === 'app') return [baseName(item.exe), item.args].filter(Boolean).join(' ');
  if (item.kind === 'shell') return state.workspaceHints.folders[item.id] || item.folder;
  const hint = item.resume !== 'new' && state.workspaceHints.sessions[item.id];
  return hint ? sessionLabel(hint) : '開新的對話';
}

/** 現在能不能存一套新的：柚伴在執行（視窗是它掃的）、還沒存滿、沒有正在掃。 */
const canSaveWorkspace = () => state.coreRunning && state.workspaces.list.length < state.workspacesMax && !state.capturing;

function renderWorkspaces(page) {
  if (featureOff(page, 'workspaces')) return;
  page.append(h('div', { class: 'page-head' },
    featureTitle('workspaces'),
    h('button', { class: 'btn btn-primary', disabled: !canSaveWorkspace(), onclick: () => openCapture(null) }, icon('save'), '存下目前的視窗')));
  if (!state.workspaces.list.length) {
    page.append(h('div', { class: 'card empty' },
      h('img', { src: currentPetImage(), alt: '' }),
      h('div', { class: 'empty-title' }, '還沒有工作區')));
    return;
  }
  for (const ws of state.workspaces.list) page.append(workspaceSection(ws));
}

/** 勾選清單最上面那一列的「全選」：全勾、全不勾、勾了一部分（顯示成一條橫線）；點下去全勾，全勾時點下去全取消。 */
function selectAll(ids, picked, onChange) {
  const n = ids.filter((id) => picked.has(id)).length;
  const input = h('input', { type: 'checkbox', checked: n > 0 && n === ids.length, disabled: !ids.length, onchange: (e) => {
    for (const id of ids) {
      if (e.target.checked) picked.add(id);
      else picked.delete(id);
    }
    onChange();
  } });
  input.indeterminate = n > 0 && n < ids.length;
  return h('label', { class: 'check' }, input, '全選');
}

/** 這一套勾的那幾項：從這套拿掉（程式本身不動），它們的分頁變成自己一個視窗。 */
async function removeChecked(ws, checked) {
  const names = ws.items.filter((i) => checked.has(i.id)).map((i) => i.title);
  const shown = names.slice(0, CONFIRM_NAMES_SHOWN).join('、') + (names.length > CONFIRM_NAMES_SHOWN ? '…' : '');
  if (!await confirmDialog({ title: `刪除 ${names.length} 項？`, detail: shown, confirm: '刪除' })) return;
  const cur = liveWorkspace(ws);
  if (!cur) return workspaceGone();
  cur.items = cur.items.filter((i) => !checked.has(i.id));
  for (const i of cur.items) if (checked.has(i.tabOf)) i.tabOf = null;
  checked.clear();
  await saveWorkspaces();
  render();
  toast(`已刪除 ${names.length} 項`);
}

/** 整套刪掉。確認框寫出「工作區」：底下就是「刪除 N 項」，按錯了看得出來刪的是整套。 */
async function removeWorkspace(ws) {
  if (!await confirmDialog({ title: `刪除工作區「${ws.name}」？`, confirm: '刪除' })) return;
  state.workspaces.list = state.workspaces.list.filter((w) => w.id !== ws.id);
  await saveWorkspaces();
  render();
  toast('已刪除');
}

function workspaceSection(ws) {
  state.workspaceChecked[ws.id] ??= new Set();
  const checked = state.workspaceChecked[ws.id];
  for (const id of [...checked]) if (!ws.items.some((i) => i.id === id)) checked.delete(id);
  const some = checked.size > 0 && checked.size < ws.items.length;
  const saved = state.workspaceHints.saved[ws.id];
  const open = async () => {
    await invoke('send_core', { command: { cmd: 'openWorkspace', id: ws.id, items: some ? [...checked] : undefined } });
    checked.clear();
    toast('開啟中');
    render();
  };
  return h('section', { class: 'section' },
    h('div', { class: 'section-head' },
      h('h2', {}, ws.name, saved ? h('span', { class: 'ws-saved', 'data-workspace': ws.id, title: fullDateTime(ws.savedAt) }, saved) : null),
      h('div', { class: 'section-actions' },
        h('button', { class: 'btn btn-danger btn-small', onclick: () => removeWorkspace(ws) }, icon('trash-2'), '刪除'),
        h('button', { class: 'btn btn-ghost btn-small', onclick: () => openWorkspaceRename(ws) }, icon('pencil'), '改名'),
        h('button', { class: 'btn btn-primary btn-small', disabled: !state.coreRunning || !ws.items.length, onclick: open }, icon('play'), some ? `開啟 ${checked.size} 項` : '全部開啟'))),
    // 清單最上面一列：左邊全選，右邊加東西（清單再長都不用捲到底）；勾了之後刪除出現在加入的左邊。
    h('div', { class: 'card list' },
      h('div', { class: 'list-row list-head' },
        ws.items.length ? selectAll(ws.items.map((i) => i.id), checked, render) : null,
        h('span', { class: 'spacer' }),
        checked.size ? h('button', { class: 'btn btn-danger btn-small', onclick: () => removeChecked(ws, checked) }, icon('trash-2'), `刪除 ${checked.size} 項`) : null,
        h('button', { class: 'btn btn-ghost btn-small', disabled: !state.coreRunning || state.capturing, onclick: () => openCapture(ws) }, icon('app-window'), '加入目前的視窗'),
        menuButton('新增', 'plus', ITEM_KINDS.map(([kind, label]) => [KIND_ICON[kind], label, () => openItemEdit(ws, newWorkspaceItem(kind), true)]))),
      displayOrder(ws).map((item) => workspaceRow(ws, item, checked))));
}

/** 關掉目前打開的選單（重畫前叫：按鈕被換掉了，選單不能留在畫面上）。 */
let closeOpenMenu = null;

/** 往下展開一個小選單的按鈕（`items`：[圖示, 字, 按了做什麼]）。
 * `iconOnly`：只放圖示（`label` 給報讀用），選單對齊按鈕左邊；`cls`：按鈕長相。
 * 選單掛在 body、照按鈕的位置擺：清單卡片會把超出去的部分裁掉。
 * 鍵盤：Enter／空白鍵／↓ 打開停在第一項（↑ 停在最後一項），↑↓ 換項，Esc 關掉回到按鈕，Tab 也關掉；點外面、捲動就關掉。 */
function menuButton(label, iconName, items, { iconOnly = false, cls = 'btn-ghost btn-small' } = {}) {
  const attrs = { type: 'button', 'aria-haspopup': 'menu', 'aria-expanded': 'false' };
  const button = iconOnly
    ? h('button', { ...attrs, class: 'icon-menu', 'aria-label': label, title: '更多' }, icon(iconName))
    : h('button', { ...attrs, class: `btn ${cls}` }, icon(iconName), label, icon('chevron-down'));
  let menu = null;
  const onOutside = (e) => { if (!menu.contains(e.target) && !button.contains(e.target)) close(false); };
  const onMove = () => close(false);
  function close(refocus) {
    if (!menu) return;
    menu.remove();
    menu = null;
    closeOpenMenu = null;
    button.setAttribute('aria-expanded', 'false');
    document.removeEventListener('pointerdown', onOutside, true);
    window.removeEventListener('scroll', onMove, true);
    window.removeEventListener('resize', onMove);
    if (refocus) button.focus();
  }
  const open = (last) => {
    closeOpenMenu?.(false);
    // 滑鼠移到哪一項焦點就跟過去：滑鼠指著一項、鍵盤又停在另一項時，畫面上不會同時亮兩項。
    const entries = items.map(([name, text, act]) => h('button', { type: 'button', role: 'menuitem', class: 'menu-item', tabindex: '-1', onmouseenter: (e) => e.currentTarget.focus({ preventScroll: true }), onclick: () => { close(false); act(); } }, icon(name), text));
    const move = (step) => {
      const i = entries.indexOf(document.activeElement);
      entries[(i + step + entries.length) % entries.length].focus();
    };
    const r = button.getBoundingClientRect();
    menu = h('div', { class: 'menu', role: 'menu', 'aria-label': label, style: `top:${r.bottom + MENU_GAP_PX}px; ${iconOnly ? `left:${r.left}px` : `right:${window.innerWidth - r.right}px`}`, onkeydown: (e) => {
      const keys = { ArrowDown: () => move(1), ArrowUp: () => move(-1), Home: () => entries[0].focus(), End: () => entries.at(-1).focus(), Escape: () => close(true), Tab: () => close(true) };
      if (!keys[e.key]) return;
      e.preventDefault();
      e.stopPropagation();
      keys[e.key]();
    } }, entries);
    document.body.append(menu);
    closeOpenMenu = close;
    button.setAttribute('aria-expanded', 'true');
    document.addEventListener('pointerdown', onOutside, true);
    window.addEventListener('scroll', onMove, true);
    window.addEventListener('resize', onMove);
    (last ? entries.at(-1) : entries[0]).focus();
  };
  button.addEventListener('click', () => (menu ? close(true) : open(false)));
  button.addEventListener('keydown', (e) => {
    if (menu || (e.key !== 'ArrowDown' && e.key !== 'ArrowUp')) return;
    e.preventDefault();
    open(e.key === 'ArrowUp');
  });
  return button;
}

function workspaceRow(ws, item, checked) {
  return h('div', { class: `list-row clickable${isTab(ws, item) ? ' ws-tab' : ''}`, onclick: () => openItemEdit(ws, item, false) },
    h('label', { class: 'check', onclick: (e) => e.stopPropagation() },
      h('input', { type: 'checkbox', checked: checked.has(item.id), 'aria-label': `選 ${item.title}`, onchange: (e) => { if (e.target.checked) checked.add(item.id); else checked.delete(item.id); render(); } })),
    itemIcon(item),
    h('div', { class: 'row-main' },
      h('div', { class: 'row-title' }, item.title),
      h('div', { class: 'row-meta' }, h('span', { class: 'ws-meta' }, itemMeta(item)))),
    isTab(ws, item) ? h('span', { class: 'tag' }, '分頁') : null,
    item.state !== 'normal' && !isTab(ws, item) ? h('span', { class: 'tag' }, WINDOW_STATES.find(([v]) => v === item.state)[1]) : null);
}

function newWorkspaceItem(kind) {
  const base = { id: newId(), title: '', ...NEW_ITEM_RECT, state: 'normal' };
  if (kind === 'app') return { ...base, kind, exe: '', args: '', cwd: '', tabOf: null };
  if (kind === 'shell') return { ...base, kind, folder: '', shell: DEFAULT_SHELL, tabOf: null };
  return { ...base, kind, folder: '', resume: 'latest', session: null, args: '', shell: DEFAULT_SHELL, tabOf: null };
}

/** 掃到的每個視窗 → 這套裡就是它的那一項（沒有對到的才勾得到）。Claude、命令列看核心認出的同一個行程（`same`），
 * 同資料夾的另一個 Claude 不算；一般程式要同一支程式、同樣的參數（檔案總管的參數就是資料夾），
 * 而且一項只對一個視窗：同一支開了好幾個時給位置最近的，跟開回來時一樣（petkit::workspace::assign_open）。 */
function matchCaptured(ws, found, same) {
  const out = new Map();
  if (!ws) return out;
  for (const c of found.filter(isTerminal)) {
    const item = ws.items.find((i) => (same[c.id] ?? []).includes(i.id));
    if (item) out.set(c.id, item);
  }
  const center = (r) => [(r.left ?? 0) * 2 + (r.width ?? 0), (r.top ?? 0) * 2 + (r.height ?? 0)];
  const distance = (a, b) => {
    const [ca, cb] = [center(a), center(b)];
    return (ca[0] - cb[0]) ** 2 + (ca[1] - cb[1]) ** 2;
  };
  for (const item of ws.items.filter((i) => i.kind === 'app')) {
    const best = found
      .filter((c) => c.kind === 'app' && !out.has(c.id) && baseName(c.exe).toLowerCase() === baseName(item.exe).toLowerCase() && c.args === item.args)
      .reduce((a, c) => (a && distance(a, item) <= distance(c, item) ? a : c), null);
    if (best) out.set(best.id, item);
  }
  return out;
}

/** 掃到的分頁跟著它的視窗：那個視窗已經在這套裡 → 加進它；不然選到的第一項當視窗，其他當它的分頁。
 * 掃到的分頁 `tabOf` 指到的是同一次掃到的第一個分頁（不一定有選，也可能本來就在這套裡），所以要換成這套裡的項目。 */
function placeTabs(ws, chosen, found, matched) {
  const windowOf = (c) => c.tabOf ?? c.id;
  const windowInWs = (key) => {
    for (const c of found.filter((x) => tabFamily(x) && windowOf(x) === key)) {
      const item = matched.get(c.id);
      if (item && tabFamily(item) === tabFamily(c)) return isTab(ws, item) ? item.tabOf : item.id;
    }
    return null;
  };
  const owner = new Map();
  return chosen.map((c) => {
    if (!tabFamily(c)) return c;
    const key = windowOf(c);
    if (!owner.has(key)) owner.set(key, windowInWs(key));
    if (!owner.get(key)) {
      owner.set(key, c.id);
      return { ...c, tabOf: null };
    }
    return { ...c, tabOf: owner.get(key) };
  });
}

/** 存下目前的視窗（`ws` 是 null）或加進某一套：叫核心掃一次，勾要的。
 * 抽屜一按就打開、掃完才列出來（`found` 是 null 時）；圖示另外向系統要，清單先出來再補上，不讓清單等它。 */
async function openCapture(ws) {
  if (state.capturing) return;
  state.capturing = true;
  render();
  let found = null;
  let matched = new Map();
  let taken = new Set();
  let free = [];
  const picked = new Set();
  let name = '';
  let draw = () => {};
  openDrawer((drawer) => {
    const valid = () => picked.size > 0;
    const save = async () => {
      const cur = ws && liveWorkspace(ws);
      if (ws && !cur) return workspaceGone();
      const chosen = placeTabs(cur, found.filter((c) => picked.has(c.id)), found, matched);
      if (cur) cur.items.push(...chosen);
      else state.workspaces.list.push({ id: newId(), name: name.trim() || unnamedWorkspace(), savedAt: isoDateTime(new Date()), items: chosen });
      await saveWorkspaces();
      closeEditor();
      render();
      toast(ws ? `已加入 ${chosen.length} 項` : '已存下');
    };
    const saveLabel = () => (picked.size ? `${ws ? '加入' : '存下'} ${picked.size} 項` : ws ? '加入' : '存下');
    const toggle = (id, on) => {
      if (on) picked.add(id);
      else picked.delete(id);
      draw();
    };
    // 分頁縮排在同一次掃到的視窗底下（那個視窗本來就在這套裡也一樣，看得出新分頁會加進去）。
    // 已加入的畫成勾好、不能改：灰色的勾、橘色的勾（這次要加）、空框（不加）三種一眼分得開，空的停用框跟空框太像。
    const row = (c) => {
      const off = taken.has(c.id);
      const tab = c.tabOf && found.some((o) => o.id === c.tabOf);
      return h(off ? 'div' : 'label', { class: `list-row${off ? ' off' : ' clickable'}${tab ? ' ws-tab' : ''}` },
        h('span', { class: 'check' }, h('input', { type: 'checkbox', checked: off || picked.has(c.id), disabled: off, 'aria-label': `選 ${c.title}`, onchange: (e) => toggle(c.id, e.target.checked) })),
        itemIcon(c),
        h('div', { class: 'row-main' },
          h('div', { class: 'row-title' }, c.title),
          h('div', { class: 'row-meta' }, h('span', { class: 'ws-meta' }, isTerminal(c) ? c.folder : baseName(c.exe)))),
        off ? h('span', { class: 'tag' }, '已加入') : tab ? h('span', { class: 'tag' }, '分頁') : null);
    };
    draw = () => keepFocus(drawer, () => {
      const scroll = drawer.querySelector('.drawer-body')?.scrollTop ?? 0;
      drawer.replaceChildren(
        h('div', { class: 'drawer-head' },
          h('h2', {}, ws ? `加入「${ws.name}」` : '存下目前的視窗'),
          h('button', { class: 'btn btn-ghost btn-small', 'aria-label': '關閉', onclick: closeEditor }, icon('x'))),
        h('div', { class: 'drawer-body' },
          ws ? null : field('名稱', h('input', { id: 'ws-name', class: 'input', maxlength: NAME_MAX, placeholder: unnamedWorkspace(), value: name, oninput: (e) => {
            name = e.target.value;
          } }), 'ws-name'),
          !found
            ? h('div', { class: 'card empty' }, h('div', { class: 'empty-title' }, '正在看有哪些視窗…'))
            : found.length
              ? h('div', { class: 'card list' },
                h('div', { class: 'list-row list-head' }, selectAll(free, picked, draw)),
                found.map(row))
              : h('div', { class: 'card empty' }, h('div', { class: 'empty-title' }, '現在沒有開著的視窗'))),
        h('div', { class: 'drawer-foot' },
          h('span', { class: 'spacer' }),
          h('button', { class: 'btn btn-ghost', onclick: closeEditor }, '取消'),
          h('button', { id: 'capture-save', class: 'btn btn-primary', disabled: !valid(), onclick: save }, icon('save'), saveLabel())));
      drawer.querySelector('.drawer-body').scrollTop = scroll;
    });
    draw();
    setTimeout(() => drawer.querySelector('#ws-name')?.focus(), 50);
  });
  const mine = editor;
  const stillOpen = () => editor === mine;
  let capture;
  try {
    capture = await invoke('capture_windows');
  } catch (e) {
    if (stillOpen()) closeEditor();
    toastError(String(e));
    return;
  } finally {
    state.capturing = false;
    render();
  }
  if (!stillOpen()) return;
  found = capture.items;
  matched = matchCaptured(ws, found, capture.same);
  taken = new Set(matched.keys());
  free = found.filter((c) => !taken.has(c.id)).map((c) => c.id);
  free.forEach((id) => picked.add(id));
  draw();
  Object.assign(state.workspaceIcons, await invoke('workspace_icons', { items: found }));
  if (stillOpen()) draw();
}

function openWorkspaceRename(ws) {
  let name = ws.name;
  openDrawer((drawer) => {
    drawer.replaceChildren(
      h('div', { class: 'drawer-head' },
        h('h2', {}, '工作區改名'),
        h('button', { class: 'btn btn-ghost btn-small', 'aria-label': '關閉', onclick: closeEditor }, icon('x'))),
      h('div', { class: 'drawer-body' },
        field('名稱', h('input', { id: 'ws-rename', class: 'input', maxlength: NAME_MAX, placeholder: unnamedWorkspace(ws), value: name, oninput: (e) => { name = e.target.value; } }), 'ws-rename')),
      h('div', { class: 'drawer-foot' },
        h('span', { class: 'spacer' }),
        h('button', { class: 'btn btn-ghost', onclick: closeEditor }, '取消'),
        h('button', { id: 'ws-rename-save', class: 'btn btn-primary', onclick: async () => {
          const cur = liveWorkspace(ws);
          if (!cur) return workspaceGone();
          cur.name = name.trim() || unnamedWorkspace(cur);
          await saveWorkspaces();
          closeEditor();
          render();
        } }, icon('check'), '儲存')));
    setTimeout(() => drawer.querySelector('#ws-rename')?.focus(), 50);
  });
}

/** 一項的編輯面板：程式（路徑、參數、起始資料夾）、Claude（資料夾、接哪一場、參數、哪種命令列、放哪個視窗）
 * 或命令列（資料夾、哪種命令列、放哪個視窗），加上位置。 */
async function openItemEdit(ws, original, isNew) {
  const d = structuredClone(original);
  let sessions = d.kind === 'claude' && d.folder ? await invoke('claude_sessions', { folder: d.folder }) : [];
  const candidates = ws.items.filter((i) => tabFamily(i) && !i.tabOf && i.id !== d.id && !ws.items.some((x) => x.tabOf === d.id && x.id === i.id));
  // 檔案總管改了程式或參數就可能不再是檔案總管：每次畫都重算能放進哪些視窗。
  const owners = () => (tabFamily(d) ? candidates.filter((o) => tabFamily(o) === tabFamily(d)) : []);
  const hint = state.workspaceHints.sessions[d.id];
  const lastFolder = state.workspaceHints.folders[d.id];
  openDrawer((drawer) => {
    const tab = () => !!d.tabOf && owners().some((o) => o.id === d.tabOf);
    const valid = () => d.title.trim()
      && (d.kind === 'app' ? d.exe.trim() : d.folder.trim())
      && (d.kind !== 'claude' || d.resume !== 'pinned' || d.session)
      && (tab() || ([d.left, d.top, d.width, d.height].every(Number.isInteger) && d.width > 0 && d.height > 0));
    const refresh = () => { drawer.querySelector('#item-save').disabled = !valid(); };
    const loadSessions = async () => {
      if (d.kind !== 'claude') return draw();
      sessions = d.folder.trim() ? await invoke('claude_sessions', { folder: d.folder.trim() }) : [];
      if (d.resume === 'pinned' && !sessions.some((s) => s.id === d.session)) d.session = sessions[0]?.id ?? null;
      draw();
    };
    const text = (key, label, placeholder, onchange) => h('input', { id: `it-${key}`, class: 'input', value: d[key] ?? '', placeholder, 'aria-label': label,
      oninput: (e) => { d[key] = e.target.value; refresh(); }, onchange });
    const withBrowse = (input, key, folder, after) => h('div', { class: 'input-row' }, input,
      h('button', { type: 'button', class: 'btn btn-secondary', onclick: async () => {
        const picked = await invoke('pick_path', { folder, start: folder ? d[key] : (d[key] ? d[key].replace(/[^\\/]+$/, '') : null) });
        if (!picked) return;
        d[key] = picked;
        await after?.();
        draw();
      } }, icon('folder-open'), '瀏覽'));
    const autoTitle = (value) => { if (!d.title.trim()) d.title = baseName(value).replace(/\.(exe|lnk)$/i, ''); };
    const num = (key, label, min) => field(label, h('input', { id: `it-${key}`, class: 'input', type: 'number', step: 1, min, value: d[key],
      oninput: (e) => { d[key] = e.target.valueAsNumber; refresh(); } }), `it-${key}`);
    const grab = async () => {
      if (state.capturing) return;
      state.capturing = true;
      draw();
      let found;
      try {
        found = (await invoke('capture_windows')).items;
      } catch (e) {
        toastError(String(e));
        return;
      } finally {
        state.capturing = false;
        draw();
      }
      const folderNow = lastFolder && sameFolder(original.folder, d.folder) ? lastFolder : d.folder;
      const match = found.find((c) => c.kind === d.kind && (isTerminal(d)
        ? sameFolder(c.folder, folderNow) && (!hint || c.session === hint.id)
        : baseName(c.exe).toLowerCase() === baseName(d.exe).toLowerCase() && c.args === d.args))
        ?? found.find((c) => c.kind === d.kind && (isTerminal(d) ? sameFolder(c.folder, folderNow) : baseName(c.exe).toLowerCase() === baseName(d.exe).toLowerCase()));
      if (!match) {
        toastError('找不到這個視窗，先把它打開');
        return;
      }
      Object.assign(d, { left: match.left, top: match.top, width: match.width, height: match.height, state: match.state });
      draw();
    };
    const save = async () => {
      d.title = d.title.trim();
      if (!tab()) d.tabOf = null;
      const cur = liveWorkspace(ws);
      if (!cur) return workspaceGone();
      const at = cur.items.findIndex((i) => i.id === d.id);
      if (at >= 0) cur.items[at] = d;
      else cur.items.push(d);
      await saveWorkspaces();
      closeEditor();
      render();
    };
    const remove = async () => {
      const cur = liveWorkspace(ws);
      if (!cur) return workspaceGone();
      cur.items = cur.items.filter((i) => i.id !== d.id);
      for (const i of cur.items) if (i.tabOf === d.id) i.tabOf = null;
      await saveWorkspaces();
      closeEditor();
      render();
      toast('已刪除');
    };
    const draw = () => {
      const app = d.kind === 'app';
      const shells = SHELL_CHOICES.some(([v]) => v === d.shell) ? SHELL_CHOICES : [...SHELL_CHOICES, [d.shell, d.shell]];
      const shellPicker = field('命令列', h('select', { id: 'it-shell', class: 'select', onchange: (e) => { d.shell = e.target.value; } },
        shells.map(([v, label]) => h('option', { value: v, selected: v === d.shell }, label))), 'it-shell');
      const tabPicker = owners().length ? field('放在', h('select', { id: 'it-tab', class: 'select', onchange: (e) => { d.tabOf = e.target.value || null; draw(); } },
        h('option', { value: '', selected: !tab() }, '自己一個視窗'),
        owners().map((o) => h('option', { value: o.id, selected: d.tabOf === o.id }, `「${o.title}」的分頁`))), 'it-tab') : null;
      const folderField = field('資料夾', withBrowse(text('folder', '資料夾', 'D:\\Repos\\my-app', async () => { autoTitle(d.folder); await loadSessions(); }), 'folder', true, async () => { autoTitle(d.folder); await loadSessions(); }), 'it-folder');
      if (d.kind === 'shell' && lastFolder && sameFolder(original.folder, d.folder) && !sameFolder(lastFolder, d.folder)) {
        folderField.append(h('div', { class: 'row-meta' }, `上次在：${lastFolder}`));
      }
      const sessionPicker = d.resume === 'pinned'
        ? (sessions.length
          ? h('select', { class: 'select', 'aria-label': '固定接哪一場', onchange: (e) => { d.session = e.target.value; refresh(); } },
            // 收起來那一格也要分左右排，不能只有字：照著選中的那一項畫。
            h('button', {}, h('selectedcontent')),
            sessions.map((s) => h('option', { value: s.id, selected: s.id === d.session }, h('span', { class: 'option-label' }, sessionLabel(s)), ' ', h('span', { class: 'option-note' }, s.when))))
          : errorNote('pinnedSession', '這個資料夾還沒有對話'))
        : d.resume === 'latest' && hint ? h('div', { class: 'row-meta' }, `上次：${sessionLabel(hint)}`) : null;
      drawer.replaceChildren(
        h('div', { class: 'drawer-head' },
          h('h2', {}, isNew ? { app: '新增程式', claude: '新增 Claude', shell: '新增命令列' }[d.kind] : '編輯'),
          h('button', { class: 'btn btn-ghost btn-small', 'aria-label': '關閉', onclick: closeEditor }, icon('x'))),
        h('div', { class: 'drawer-body' },
          field('名稱', text('title', '名稱'), 'it-title'),
          app ? [
            field('程式', withBrowse(text('exe', '程式', 'C:\\Program Files\\Notepad++\\notepad++.exe', () => autoTitle(d.exe)), 'exe', false, () => autoTitle(d.exe)), 'it-exe'),
            field('參數', text('args', '參數', '--new-window'), 'it-args'),
            field('起始資料夾', withBrowse(text('cwd', '起始資料夾'), 'cwd', true), 'it-cwd'),
            tabPicker,
          ] : d.kind === 'shell' ? [
            folderField,
            shellPicker,
            tabPicker,
          ] : [
            folderField,
            h('div', { class: 'field' }, h('div', { class: 'field-label' }, '接哪一場'),
              segmented(RESUME_CHOICES, d.resume, (v) => {
                d.resume = v;
                if (v === 'pinned' && !sessions.some((s) => s.id === d.session)) d.session = sessions[0]?.id ?? null;
                draw();
              }),
              sessionPicker),
            field('Claude 參數', text('args', 'Claude 參數', '--model opus'), 'it-args'),
            shellPicker,
            tabPicker,
          ],
          tab() ? null : [
            h('div', { class: 'field-pair' }, num('left', 'X'), num('top', 'Y')),
            h('div', { class: 'field-pair' }, num('width', '寬', 1), num('height', '高', 1)),
            h('div', { class: 'field' }, h('div', { class: 'field-label' }, '開好之後'),
              segmented(WINDOW_STATES, d.state, (v) => { d.state = v; draw(); })),
            h('div', { class: 'row ws-place' },
              h('span', { class: 'spacer' }),
              h('button', { type: 'button', class: 'btn btn-secondary btn-small', disabled: !state.coreRunning || state.capturing, onclick: grab }, icon('window-pin'), state.capturing ? '找視窗中…' : '用它現在的位置')),
          ]),
        h('div', { class: 'drawer-foot' },
          isNew ? null : h('button', { class: 'btn btn-danger', onclick: remove }, icon('trash-2'), '刪除'),
          h('span', { class: 'spacer' }),
          h('button', { class: 'btn btn-ghost', onclick: closeEditor }, '取消'),
          h('button', { id: 'item-save', class: 'btn btn-primary', disabled: !valid(), onclick: save }, icon('check'), '儲存')));
    };
    draw();
    setTimeout(() => drawer.querySelector(isNew ? (d.kind === 'app' ? '#it-exe' : '#it-folder') : '#it-title')?.focus(), 50);
  });
}

// ---------- 頁面：專注 ----------

function renderFocus(page) {
  if (featureOff(page, 'focus')) return;
  const c = state.config;
  const set = async (key, value) => { c[key] = value; await saveConfig(); render(); };
  page.append(h('div', { class: 'page-head' },
    featureTitle('focus'),
    focusButton()));
  page.append(subSection('時間', h('div', { class: 'card' },
    settingRow('專注', segmented(FOCUS_CHOICES, c.focusMinutes, (v) => set('focusMinutes', v))),
    settingRow('短休息', segmented(SHORT_BREAK_CHOICES, c.shortBreakMinutes, (v) => set('shortBreakMinutes', v))),
    settingRow(`長休息（每 ${c.focusRoundsBeforeLong} 輪一次）`, segmented(LONG_BREAK_CHOICES, c.longBreakMinutes, (v) => set('longBreakMinutes', v))),
    settingRow('休息完自動開始下一輪', configSwitch('focusAutoContinue', '休息完自動開始下一輪')))));
  page.append(subSection('顯示', h('div', { class: 'card' },
    settingRow('跳出方式', segmented(STYLE_CHOICES, c.focusStyle, (v) => set('focusStyle', v))),
    settingRow('倒數', segmented(COUNTDOWN_CHOICES, c.focusCountdown, (v) => set('focusCountdown', v))))));
}

/** 沒在專注是「開始專注」，專注／休息中是「停止專注（還剩幾分）」（還剩幾分跟右鍵選單同一份）。 */
function focusButton() {
  const send = async (cmd) => { await invoke('send_core', { command: { cmd } }); await refreshFocus(); };
  return state.focusStopLabel
    ? h('button', { class: 'btn btn-secondary', disabled: !state.coreRunning, onclick: () => send('focusStop') }, icon('x'), state.focusStopLabel)
    : h('button', { class: 'btn btn-primary', disabled: !state.coreRunning, onclick: () => send('focusStart') }, icon('tomato'), '開始專注');
}

/** `send_core` 等核心做完指令才回來，送完馬上讀就是新的狀態。 */
async function refreshFocus() {
  const label = await invoke('focus_stop_label');
  if (label === state.focusStopLabel) return;
  state.focusStopLabel = label;
  if (state.page === 'focus') render();
}

// ---------- 頁面：傳話 ----------
// 傳話紀錄只讀：完成、清除、看過了都送指令給核心（只有核心寫那個檔），`send_core` 等核心做完才回來，接著讀回來。

async function refreshRelayLog() {
  state.relayLog = await invoke('load_relay_log');
}

async function relayCommand(command) {
  await invoke('send_core', { command });
  await refreshRelayLog();
  render();
}

/** 貼給 AI 的一段話：叫它自己去看 `--relay-help`、照裡面的說明接 Claude Code 的 hook（路徑寫實際的位置）。 */
function relayPrompt() {
  const exe = state.coreExe ? `"${state.coreExe}"` : 'Youban.exe';
  return [
    '我裝了桌寵「柚伴」，可以透過牠跟我說話。',
    `先執行 ${exe} --relay-help 看完整用法（在 PowerShell 要在後面接 | Out-String 才看得到輸出）。`,
    '照說明裡的 CLAUDE CODE HOOKS 幫我接 Claude Code 的 hook：做完事、或要我決定的時候都透過柚伴通知我。',
    '動手前先問我：要接全部專案還是只接某幾個、框上想寫什麼。',
  ].join('\n');
}

/** 還沒按完成的確認框：清除時留著，要按「完成」才算數。 */
const relayWaiting = (e) => e.style === 'confirm' && !e.done;

function renderRelay(page) {
  if (featureOff(page, 'relay')) return;
  const c = state.config;
  const set = async (key, value) => { c[key] = value; await saveConfig(); render(); };
  const entries = state.relayLog?.entries ?? [];
  // 新的在上面；來源照最近一則的先後排。
  const groups = Map.groupBy([...entries].reverse(), (e) => e.from ?? null);
  page.append(h('div', { class: 'page-head' },
    featureTitle('relay'),
    // 只有一個來源時，跟那個來源自己的「清除」是同一件事。
    groups.size > 1 ? h('button', { class: 'btn btn-secondary', disabled: !state.coreRunning || entries.every(relayWaiting), onclick: () => relayCommand({ cmd: 'relayLogClear' }) }, icon('trash-2'), '全部清除') : null));
  page.append(h('div', { class: 'page-hint' },
    h('span', {}, '完整用法：', h('code', {}, RELAY_HELP_COMMAND)),
    h('button', { class: 'btn btn-ghost btn-small', onclick: async () => { await navigator.clipboard.writeText(relayPrompt()); toast('已複製，貼給 AI 就好'); } }, icon('copy'), '複製給 AI 的說明')));
  // 一個來源一組（標題是來源的名字），都放在「紀錄」這一段裡。
  page.append(subSection('紀錄', entries.length
    ? [...groups].map(([from, list]) => h('div', { class: 'relay-group selectable' },
      h('div', { class: 'section-head' },
        h('h3', {}, from ?? RELAY_NO_SENDER),
        h('button', { class: 'btn btn-ghost btn-small', disabled: !state.coreRunning || list.every(relayWaiting), onclick: () => relayCommand({ cmd: 'relayLogClear', from }) }, icon('trash-2'), '清除')),
      h('div', { class: 'card list' }, list.map(relayRow))))
    : h('div', { class: 'card empty selectable' },
      h('img', { src: currentPetImage(), alt: '' }),
      h('div', { class: 'empty-title' }, '還沒有人傳話給你'),
      h('div', { class: 'empty-desc' }, RELAY_EXAMPLE))));
  page.append(subSection('保留', h('div', { class: 'card' },
    settingRow('紀錄留幾天', segmented(state.relayKeepDaysChoices.map((d) => [d, `${d} 天`]), c.relayKeepDays, (v) => set('relayKeepDays', v))),
    settingRow('最多留幾則', segmented(state.relayMaxEntriesChoices.map((n) => [n, `${n} 則`]), c.relayMaxEntries, (v) => set('relayMaxEntries', v))))));
}

function relayRow(e) {
  const waiting = relayWaiting(e);
  return h('div', { class: 'list-row wrap' },
    h('span', { class: `row-dot${waiting ? '' : ' muted'}`, title: styleLabel(e.style) }, icon(e.style === 'notice' ? 'message-dots' : 'bell')),
    h('div', { class: 'row-main' },
      h('div', { class: 'row-title' }, e.title),
      h('div', { class: 'row-meta' }, h('span', {}, friendlyWhen(e.at)), e.detail ? h('span', {}, e.detail) : null)),
    waiting ? h('button', { class: 'btn btn-primary btn-small', disabled: !state.coreRunning, onclick: () => relayCommand({ cmd: 'relayDone', key: e.key }) }, icon('check'), '完成') : null);
}

/** 看到傳話頁 = 都看過了（右鍵選單上的未讀數字歸零）；停在這頁時新進來的也算。 */
async function markRelaySeen() {
  const { entries, seenUntil } = state.relayLog;
  if (!state.coreRunning || !entries.some((e) => !seenUntil || e.at > seenUntil)) return;
  await invoke('send_core', { command: { cmd: 'relayLogSeen' } });
  await refreshRelayLog();
}

// ---------- 頁面：天氣 ----------

function renderWeather(page) {
  if (featureOff(page, 'weather')) return;
  const c = state.config;
  const set = async (key, value) => {
    c[key] = value;
    await saveConfig();
    // 換了地點或來源：舊的預報先拿掉，核心抓好新的時快取檔會變（`RELOADERS.weather`）。
    if (key === 'weatherTown' || key === 'weatherSource') await refreshForecast();
    render();
  };
  const town = state.towns.find((t) => t.code === c.weatherTown);
  const pickTown = (code) => { state.locate.error = null; set('weatherTown', code); };
  if (!town) {
    // 沒有地點，核心什麼都不會講（`WeatherModule::tick`）：這一步做完，其他設定才出現。
    page.append(h('div', { class: 'page-head' }, featureTitle('weather')));
    page.append(h('div', { class: 'card empty' },
      h('img', { src: currentPetImage(), alt: '' }),
      h('div', { class: 'empty-title' }, '先選地點，才看得到天氣'),
      h('div', { class: 'row' }, locateButton(set, 'btn-primary'), townPicker(null, pickTown)),
      locateError()));
    return;
  }
  page.append(h('div', { class: 'page-head' },
    featureTitle('weather'),
    h('button', { class: 'btn btn-secondary btn-small', disabled: !state.coreRunning, onclick: () => invoke('send_core', { command: { cmd: 'weather', day: 'today' } }) }, icon('play'), '看看樣子')));
  page.append(subSection('預報', forecastCard()));
  page.append(subSection('講天氣', h('div', { class: 'card' },
    settingRow('地點', h('div', { class: 'row' }, townPicker(town, pickTown), locateButton(set)), locateError()),
    settingRow('講今天的天氣', timeSwitch('weatherToday', 'weatherTodayAt', '講今天的天氣')),
    settingRow('講明天的天氣', timeSwitch('weatherTomorrow', 'weatherTomorrowAt', '講明天的天氣')),
    settingRow('跳出方式', segmented(STYLE_CHOICES, c.weatherStyle, (v) => set('weatherStyle', v))))));
  page.append(subSection('資料來源', h('div', { class: 'card' },
    settingRow('資料來源', segmented(WEATHER_SOURCES, c.weatherSource, (v) => set('weatherSource', v))),
    c.weatherSource === 'cwa' ? cwaKeyRow() : null)));
  const [, sourceName] = WEATHER_SOURCES.find(([v]) => v === c.weatherSource);
  const fetched = state.forecast?.fetchedAt;
  page.append(h('p', { class: 'attribution' }, `天氣資料：${sourceName}`, fetched ? ` · ${fetched.slice(11, 16)} 更新` : ''));
}

async function refreshForecast() {
  const c = state.config;
  state.forecast = c.weatherTown ? await invoke('weather_forecast', { town: c.weatherTown, source: c.weatherSource }) : null;
}

/** 今天／明天分頁＋一行總結（跟桌寵講的同一段時間），底下逐小時的圖：天氣圖示、溫度折線、降雨長條共用一條時間軸。 */
function forecastCard() {
  const f = state.forecast;
  const hasHours = f && (f.today.hours.length || f.tomorrow.hours.length);
  if (!hasHours) {
    const error = f?.error ? FORECAST_ERRORS[f.error] : null;
    return h('div', { class: 'card forecast-empty' }, error ? errorNote('forecast', error) : '正在看天氣…');
  }
  // 今天剩的鐘點都沒資料（半夜剛過、資料還沒更新）就看明天。
  const pick = state.weatherDay === 'tomorrow' || !f.today.hours.length ? 'tomorrow' : 'today';
  const day = f[pick];
  const s = day.summary;
  return h('div', { class: 'card forecast' },
    h('div', { class: 'fc-head' },
      segmented(FORECAST_DAYS, pick, (d) => { state.weatherDay = d; render(); }),
      s ? h('div', { class: 'fc-summary' }, skyIcon(s.sky), SKIES[s.sky][1],
        h('span', { class: 'fc-range' }, `${s.min}～${s.max}°`),
        h('span', { class: 'fc-rain' }, rainIcon(), `${s.rainChance}%`)) : null),
    day.hours.length ? forecastChart(day.hours, pick === 'today') : null);
}

function skyIcon(sky) {
  const [name, label] = SKIES[sky];
  return h('span', { class: 'icon', style: `--i:url(icons/${name}.svg)`, role: 'img', 'aria-label': label });
}

/** 降雨機率的雨滴：跟長條同一個藍色，看到長條就知道是降雨機率。 */
const rainIcon = () => h('span', { class: 'icon fc-drop', style: '--i:url(icons/droplet.svg)', role: 'img', 'aria-label': '降雨機率' });

const svg = (tag, attrs, ...children) => {
  const el = document.createElementNS('http://www.w3.org/2000/svg', tag);
  for (const [k, v] of Object.entries(attrs)) el.setAttribute(k, v);
  el.append(...children.flat(Infinity).filter(Boolean));
  return el;
};

/** 逐小時的圖。橫向位置用百分比，視窗變寬變窄都對得齊上下的圖示與鐘點；溫度、降雨是兩段各自的刻度（不共用一個軸）。 */
function forecastChart(hours, isToday) {
  const n = hours.length;
  const x = (i) => `${((i + 0.5) / n) * 100}%`;
  const label = (hr, i) => (isToday && i === 0 ? '現在' : `${Number(hr.at.slice(11, 13))}`);

  // 溫度：最低到最高撐滿圖的高度（上面留標數字的空間），差不到 `TEMP_MIN_SPAN` 度就以中間為準撐開到那麼寬。
  const temps = hours.map((hr) => hr.temp);
  const lo = Math.min(...temps);
  const hi = Math.max(...temps);
  const span = Math.max(hi - lo, TEMP_MIN_SPAN);
  const floor = (hi + lo) / 2 - span / 2;
  const top = 22;
  const bottom = TEMP_CHART_H - 8;
  const y = (t) => bottom - ((t - floor) / span) * (bottom - top);
  const hiAt = temps.indexOf(hi);
  const loAt = temps.indexOf(lo);
  const labeled = (i) => i === 0 || i === n - 1 || i === hiAt || i === loAt || Number(hours[i].at.slice(11, 13)) % TEMP_LABEL_EVERY === 0;
  const tempSvg = svg('svg', { class: 'fc-temp', height: TEMP_CHART_H, 'aria-hidden': 'true' },
    hours.slice(1).map((hr, i) => svg('line', { x1: x(i), y1: y(temps[i]), x2: x(i + 1), y2: y(hr.temp) })),
    hours.map((hr, i) => (labeled(i) ? [
      svg('circle', { cx: x(i), cy: y(hr.temp), r: 4 }),
      svg('text', { x: x(i), y: y(hr.temp) - 9 }, `${Math.round(hr.temp)}°`),
    ] : null)));

  // 降雨：長條高度就是降雨機率（0～100%），有長條就標數字；0% 不畫也不標（滑過去看）。
  // 數字不帶「%」：明天 24 格每格不到 30px，「100%」會跟隔壁疊在一起；是百分比由上面總結的雨滴＋「%」講。
  // 長條往下多畫一截再被圖的下緣切掉：上面圓角、貼著底線那頭是直的。
  const barH = RAIN_CHART_H - RAIN_LABEL_SPACE;
  const barFrac = Math.min(0.5, (RAIN_BAR_MAX_PX * n) / FORECAST_CHART_PX);
  const rainSvg = svg('svg', { class: 'fc-rainbars', height: RAIN_CHART_H, 'aria-hidden': 'true' },
    svg('line', { class: 'fc-base', x1: '0%', y1: RAIN_CHART_H - 0.5, x2: '100%', y2: RAIN_CHART_H - 0.5 }),
    hours.map((hr, i) => {
      if (!hr.rainChance) return null;
      const hgt = Math.max(2, (hr.rainChance / 100) * barH);
      return [
        svg('rect', { x: `${((i + 0.5 - barFrac / 2) / n) * 100}%`, y: RAIN_CHART_H - hgt, width: `${(barFrac / n) * 100}%`, height: hgt + 4, rx: 4 }),
        svg('text', { x: x(i), y: RAIN_CHART_H - hgt - 4 }, `${hr.rainChance}`),
      ];
    }));

  const grid = (cls, cells) => h('div', { class: `fc-grid ${cls}`, style: `--n:${n}` }, cells);
  // 滑過一欄：整欄淡淡亮起來，上面浮出那個鐘點的全部數字（圖上只標了一部分）。
  const cols = grid('fc-cols', hours.map((hr, i) => {
    const text = `${label(hr, i)}${isToday && i === 0 ? '' : ' 點'}　${SKIES[hr.sky][1]}　${Math.round(hr.temp)}°　降雨 ${hr.rainChance}%`;
    const edge = i < 2 ? 'start' : i >= n - 2 ? 'end' : '';
    return h('div', { class: 'fc-col', role: 'listitem', 'aria-label': text }, h('span', { class: `fc-tip ${edge}` }, text));
  }));
  cols.setAttribute('role', 'list');
  return h('div', { class: 'fc-chart' },
    grid('fc-icons', hours.map((hr) => skyIcon(hr.sky))),
    tempSvg,
    rainSvg,
    grid('fc-times', hours.map((hr, i) => h('span', {}, label(hr, i)))),
    cols);
}

/** 縣市 → 鄉鎮。還沒選過時只有縣市那一格；換縣市就先選那個縣市的第一個鄉鎮。 */
function townPicker(town, onPick) {
  const counties = [...new Set(state.towns.map((t) => t.county))];
  const county = town?.county;
  const countySelect = h('select', { class: 'select', 'aria-label': '縣市', onchange: (e) => onPick(state.towns.find((t) => t.county === e.target.value).code) },
    county ? null : h('option', { value: '', selected: true, disabled: true }, '選縣市'),
    counties.map((name) => h('option', { value: name, selected: name === county }, name)));
  const townSelect = county
    ? h('select', { class: 'select', 'aria-label': '鄉鎮市區', onchange: (e) => onPick(e.target.value) },
      state.towns.filter((t) => t.county === county).map((t) => h('option', { value: t.code, selected: t.code === town.code }, t.name)))
    : null;
  return h('div', { class: 'row' }, countySelect, townSelect);
}

/** 問 Windows 目前在哪，選最近的鄉鎮。還沒選過地點時它是那一頁的主要動作（`kind`）。 */
function locateButton(set, kind = 'btn-secondary') {
  const l = state.locate;
  const locate = async () => {
    l.busy = true;
    l.error = null;
    render();
    try {
      await set('weatherTown', await invoke('locate_town'));
    } catch (e) {
      l.error = e;
    }
    l.busy = false;
    render();
  };
  return h('button', { class: `btn ${kind} btn-small`, disabled: l.busy, onclick: locate }, icon('map-pin'), l.busy ? '找位置中…' : '目前位置');
}

/** 定位失敗的原因與接下來怎麼辦（`LocateError`）。 */
function locateError() {
  const e = state.locate.error;
  if (!e) return null;
  if (e === 'denied') {
    return errorNote('locate', 'Windows 的定位沒開',
      h('button', { class: 'btn btn-secondary btn-small', onclick: () => invoke('open_location_settings') }, icon('settings'), '打開定位設定'));
  }
  return errorNote('locate', e === 'outsideTaiwan' ? '目前位置不在台灣，請直接選縣市' : '找不到目前位置，請直接選縣市');
}

/** 幾點講＋開關：關著時時間那格停用。
 *  時間格每打一個數字就發一次 change，打「17」的「1」時值已經是 01:00：這時存了，核心會當成 01:00 已經過了馬上講；
 *  這時重畫，換上的新格子會把接著打的「7」當成新的一格（變 07）。所以停手一下或離開那格才存，而且不重畫。 */
function timeSwitch(onKey, atKey, label) {
  const c = state.config;
  let timer = null;
  const commit = (e) => {
    clearTimeout(timer);
    const v = e.target.value;
    if (v && v !== c[atKey]) {
      c[atKey] = v;
      saveConfig();
    }
  };
  return h('div', { class: 'row' },
    h('input', {
      class: 'input input-time', type: 'time', value: c[atKey], disabled: !c[onKey], 'aria-label': `${label}的時間`,
      onchange: (e) => { clearTimeout(timer); timer = setTimeout(() => commit(e), TIME_COMMIT_DELAY_MS); },
      onblur: commit,
    }),
    configSwitch(onKey, label));
}

/** 氣象署的授權碼：存在 Windows 認證管理員，畫面上只露末四碼。存之前設定程式先拿去氣象署試一次。 */
function cwaKeyRow() {
  const k = state.cwaKey;
  if (k.tail && !k.editing) {
    return settingRow('授權碼', h('div', { class: 'row' },
      h('span', { class: 'key-tail' }, `••••${k.tail}`),
      h('button', { class: 'btn btn-secondary btn-small', onclick: () => { k.editing = true; k.error = ''; render(); } }, '換一把'),
      h('button', { class: 'btn btn-danger btn-small', onclick: async () => { await invoke('clear_cwa_key'); k.tail = null; render(); } }, '移除')));
  }
  const input = h('input', { class: 'input input-key', type: 'text', autocomplete: 'off', spellcheck: 'false', placeholder: 'CWA-1234ABCD-…', 'aria-label': '授權碼' });
  const save = async (e) => {
    k.saving = true;
    k.error = '';
    e.target.disabled = true;
    e.target.textContent = '試試看…';
    try {
      const verified = await invoke('set_cwa_key', { key: input.value, town: state.config.weatherTown });
      k.tail = await invoke('cwa_key_tail');
      k.editing = false;
      toast(verified ? '存好了' : '存好了，連不上氣象署所以還沒試過');
    } catch (err) {
      k.error = String(err);
    }
    k.saving = false;
    render();
  };
  return h('div', { class: 'setting' },
    h('div', { class: 'setting-main' },
      h('div', { class: 'setting-title' }, '授權碼'),
      k.error ? errorNote('cwaKey', k.error) : h('button', { class: 'btn btn-secondary btn-small setting-action', onclick: () => invoke('open_cwa_site') }, '去氣象署申請')),
    h('div', { class: 'row' }, input, h('button', { class: 'btn btn-primary btn-small', disabled: k.saving, onclick: save }, '儲存')));
}

// ---------- 頁面：一般 ----------

function renderGeneral(page) {
  page.append(h('div', { class: 'page-head' }, h('h1', {}, '一般')));
  const autostart = h('label', { class: 'switch' },
    h('input', { type: 'checkbox', checked: !!state.autostart, disabled: state.autostart === null, 'aria-label': '開機自動啟動', onchange: async (e) => {
      const on = e.target.checked;
      state.autostartError = '';
      try {
        await invoke('set_autostart', { on });
        state.autostart = on;
        toast(on ? '已設定開機自動啟動' : '已取消開機自動啟動');
      } catch (err) {
        state.autostartError = String(err);
      }
      state.autostart = await invoke('autostart_status').catch(() => state.autostart);
      render();
    } }),
    h('span'));
  page.append(subSection('程式', h('div', { class: 'card' },
    h('div', { class: 'setting' },
      h('div', { class: 'setting-main' },
        h('div', { class: 'setting-title' }, '開機自動啟動'),
        state.autostartError ? errorNote('autostart', state.autostartError) : null),
      autostart),
    settingRow('自動更新', configSwitch('autoUpdate', '自動更新')),
    updateRow(),
    settingRow('外觀', segmented(COLOR_SCHEMES, state.config.colorScheme, async (v) => { state.config.colorScheme = v; await saveConfig(); render(); })))));
  page.append(renderBoxes());
}

// ---------- 一般：跳出來的框 ----------
// 提醒音、全螢幕、「稍後」、提示框留多久是所有功能的框共用的（核心的 `Config`），所以放一般頁：
// 放在提醒頁的話，把提醒關掉就找不到了，專注、天氣、傳話的框卻照樣在用。
// 兩張框照桌寵頭上的樣子畫（`petcore::bubble`），設定就放在它管的那張底下。

/** 這一段的標題，也是提醒頁「去設定」跳過來的子分類。 */
const BOXES_TITLE = '跳出來的框';
const BOX_NAMES = { confirm: '確認框', notice: '提示框' };

/** 桌寵頭上那種框的樣板：`buttons` 是 [字, 主要的, 畫一個滑鼠指著]，`back` = 「稍後」展開後的「返回」，`ring` = 提示框的倒數圈。 */
function mockCard({ iconName, time, title, buttons = [], back = false, ring = false }) {
  return h('div', { class: 'mock-card', 'aria-hidden': 'true' },
    h('div', { class: 'mock-head' },
      h('span', { class: 'mock-tile' }, icon(iconName)),
      h('div', { class: 'mock-text' },
        h('div', { class: 'mock-time' }, h('span', {}, time), back ? h('span', { class: 'mock-back' }, icon('chevron-left'), '返回') : null),
        h('div', { class: 'mock-title' }, title)),
      ring ? h('span', { class: 'mock-close', style: `--secs:${state.config.noticeSecs}s` }, icon('x')) : null),
    buttons.length ? h('div', { class: 'mock-buttons' }, buttons.map(([label, primary, pointed]) =>
      h('span', { class: `mock-btn${primary ? ' primary' : ''}${pointed ? ' pointed' : ''}` }, label))) : null);
}

function renderBoxes() {
  const c = state.config;
  const set = async (key, value) => { c[key] = value; await saveConfig(); render(); };
  // 只算挑得到的（設定檔可能被手改過、或存著舊版有過的選項）：不然看不到的那個也佔一格。
  const picks = c.snoozeMinutes.filter((m) => state.snoozeOptions.some(([v]) => v === m)).sort((a, b) => a - b);
  const snoozeLabel = (m) => (state.snoozeOptions.find(([v]) => v === m) ?? [m, `${m} 分鐘`])[1];
  return subSection(BOXES_TITLE,
    h('div', { class: 'card box-demo' },
      h('div', { class: 'box-demo-head' }, boxTitle('confirm'), previewButton('confirm', '這是確認框的樣子')),
      h('div', { class: 'box-demo-stage' },
        mockCard({ iconName: 'bell-ring', time: '14:00', title: '喝水時間', buttons: [['完成', true], ['稍後', false, true]] }),
        h('span', { class: 'box-demo-arrow', 'aria-hidden': 'true' }, icon('chevron-right')),
        mockCard({ iconName: 'bell-ring', time: '14:00', title: '喝水時間', back: true, buttons: picks.map((m) => [snoozeLabel(m), false]) })),
      h('div', { class: 'setting setting-stack' },
        h('div', { class: 'setting-main' },
          h('div', { class: 'setting-title' }, '按「稍後」可以選', h('span', { class: 'title-note' }, `${picks.length}/${state.snoozeMax}`))),
        snoozeChips(picks))),
    h('div', { class: 'card box-demo' },
      h('div', { class: 'box-demo-head' }, boxTitle('notice'), previewButton('notice', '這是提示框的樣子')),
      h('div', { class: 'box-demo-stage' },
        mockCard({ iconName: 'message-dots', time: '14:30', title: '看看遠方，讓眼睛休息', ring: true })),
      settingRow('留多久', segmented(state.noticeSecsChoices.map((s) => [s, `${s} 秒`]), c.noticeSecs, (v) => set('noticeSecs', v)))),
    h('div', { class: 'card' },
      settingRow('提醒音', configSwitch('reminderSound', '提醒音')),
      settingRow('全螢幕時照樣跳出來', configSwitch('remindInFullscreen', '全螢幕時照樣跳出來'))));
}

/** 框的名字（`CONTEXT.md`、玩家說明用的叫法），後面淡淡帶上「跳出方式」選項的字，兩邊對得起來。 */
function boxTitle(style) {
  return h('span', { class: 'setting-title' }, BOX_NAMES[style], h('span', { class: 'title-note' }, styleLabel(style)));
}

/** 「稍後」的時間：點一下加入、再點一下拿掉；最多 `snoozeMax` 個，至少留一個。存的時候由小排到大（框上也是這個順序）。 */
function snoozeChips(picks) {
  const full = picks.length >= state.snoozeMax;
  const toggle = async (m) => {
    const next = picks.includes(m) ? picks.filter((x) => x !== m) : [...picks, m];
    state.config.snoozeMinutes = next.sort((a, b) => a - b);
    await saveConfig();
    render();
  };
  return h('div', { class: 'chips chips-wrap', role: 'group', 'aria-label': '按「稍後」可以選' },
    state.snoozeOptions.map(([m, label]) => {
      const on = picks.includes(m);
      return h('button', { type: 'button', class: 'chip chip-pill', 'aria-pressed': String(on), disabled: on ? picks.length === 1 : full, onclick: () => toggle(m) }, label);
    }));
}

function updateRow() {
  const u = state.update;
  const busy = UPDATE_BUSY.includes(u?.state);
  const text = {
    checking: '檢查中…',
    downloading: `下載新版 ${u?.version} 中…`,
    upToDate: '已經是最新版',
    ready: `新版 ${u?.version} 準備好了`,
    failed: '連不上更新伺服器，請稍後再試',
    unavailable: '開發中的版本不會更新',
  }[u?.state];
  const button = u?.state === 'ready'
    ? h('button', { class: 'btn btn-primary btn-small', disabled: !state.coreRunning, onclick: () => invoke('apply_update') }, '現在更新')
    : h('button', { class: 'btn btn-secondary btn-small', disabled: busy || !state.coreRunning, onclick: checkUpdate }, '檢查更新');
  return h('div', { class: 'setting' },
    h('div', { class: 'setting-main' },
      h('div', { class: 'setting-title' }, `目前版本 ${state.version}`),
      text && u.state === 'failed' ? errorNote('update', text) : text ? h('div', { class: 'setting-desc', role: 'status' }, text) : null),
    button);
}

/** 核心查的進度會寫進檔案，接下來每一步由 `data-changed` 跟上。 */
async function checkUpdate() {
  await invoke('send_core', { command: { cmd: 'checkUpdate' } });
  state.update = await invoke('update_status');
  if (state.page === 'general') render();
}

// ---------- 頁面：截圖 ----------
// 快捷鍵那格點一下就開始錄：按鍵由設定程式那邊接（`src/hotkey_record.rs`，被別的程式佔走的組合網頁收不到），
// 錄到的組合再問能不能用（`check_hotkey`），能用才存。

const HOTKEY_ERRORS = {
  taken: '被別的程式用走了，換一組試試',
  typing: '單按字母、數字會跟打字撞到，加上 Ctrl、Alt 或 Win',
  bad: '這個鍵不能當快捷鍵，換一個試試',
};
/** 柚伴的快捷鍵：設定檔欄位名 → 名字（撞到時講出撞到哪一個）。屬於哪個功能、撞鍵的規則都在 `petkit::config::HOTKEY_FIELDS`。 */
const HOTKEYS = { snipKey: '截圖快捷鍵', pinKey: '釘圖快捷鍵', pinsHideKey: '藏起全部釘圖', clickerKey: '開始連點', clickerStopKey: '停止連點' };
/** 開關功能時，這個功能的鍵上次留下的錯誤都不再算數；關掉時，別的列「跟它撞了」的也是。 */
function forgetHotkeyErrors(feature, on) {
  for (const key of Object.keys(HOTKEYS)) {
    const clashedWithIt = !on && state.hotkeyError[key] === 'own' && state.hotkeyFeature[state.hotkeyClash[key]] === feature;
    if (state.hotkeyFeature[key] === feature || clashedWithIt) delete state.hotkeyError[key];
  }
}
/** 功能剛打開：鍵照舊，跟開著的功能撞了的空出來、那一列講是跟哪一組撞的；被別的程式佔走的馬上標出來。 */
async function turnOnFeatureHotkeys(feature) {
  const { config, clashes, taken } = await invoke('feature_turned_on', { config: state.config, feature });
  state.config = config;
  for (const [key, other] of Object.entries(clashes)) {
    state.hotkeyError[key] = 'own';
    state.hotkeyClash[key] = other;
  }
  // 跟柚伴寫的 hotkeys.json 同一份清單：柚伴接手後重讀那個檔，紅字跟著消失。
  state.hotkeyStatus = [...new Set([...state.hotkeyStatus, ...taken])];
}
/** 跟 `other` 撞了：同一頁只講名字，別頁的連頁名一起講。 */
function clashText(key, other) {
  const page = state.hotkeyFeature[other];
  const where = page === state.hotkeyFeature[key] ? '' : `「${FEATURES.find(([k]) => k === page)[1]}」頁的`;
  return `跟${where}「${HOTKEYS[other]}」一樣了，換一組試試`;
}
async function refreshHotkeyStatus() {
  state.hotkeyStatus = await invoke('hotkey_status');
}

async function setHotkey(key, value) {
  state.config[key] = value;
  await saveConfig();
  render();
}

function startRecording(key) {
  state.recording = key;
  delete state.hotkeyError[key];
  invoke('record_hotkey_start');
  document.addEventListener('mousedown', onRecordClickAway, true);
  window.addEventListener('blur', cancelRecording);
  render();
}

/** 錄到了（設定程式那邊自己會停）或不錄了：畫面回到平常的樣子。 */
function endRecording() {
  state.recording = null;
  document.removeEventListener('mousedown', onRecordClickAway, true);
  window.removeEventListener('blur', cancelRecording);
  render();
}

function cancelRecording() {
  if (!state.recording) return;
  invoke('record_hotkey_stop');
  endRecording();
}

/** 錄的時候點了別的地方 = 不錄了（點的是那顆鈕自己的話交給它的 onclick）。 */
function onRecordClickAway(e) {
  if (!e.target.closest('.hotkey')) cancelRecording();
}

/** `hotkey-recorded`：`{ kind: 'cancel' | 'bad' | 'key', text }`（`src/hotkey_record.rs` 的 `Recorded`）。 */
async function onHotkeyRecorded({ kind, text }) {
  const key = state.recording;
  if (!key) return;
  if (kind === 'bad') state.hotkeyError[key] = 'bad';
  if (kind === 'key' && text !== state.config[key]) {
    try {
      state.config[key] = await invoke('check_hotkey', { config: state.config, field: key, text });
      await saveConfig();
    } catch ({ reason, with: other }) {
      state.hotkeyError[key] = reason;
      if (other) state.hotkeyClash[key] = other;
    }
  }
  endRecording();
}

/**
 * 快捷鍵那一列：點那格開始錄，旁邊「清除」= 不用快捷鍵；不能用的原因直接寫在標題底下（取代說明）。
 * `title` 換掉列上的標題（撞鍵時講的名字還是 `HOTKEYS` 的）。
 */
function hotkeyRow(key, desc, title = HOTKEYS[key]) {
  const value = state.config[key];
  const recording = state.recording === key;
  const error = state.hotkeyError[key] ?? (value && state.hotkeyStatus.includes(value) ? 'taken' : null);
  const caps = recording ? '按下新的組合鍵…' : value ? value.split('+').map((k) => h('kbd', {}, k)) : '不用快捷鍵';
  const errorText = error === 'own' ? clashText(key, state.hotkeyClash[key]) : HOTKEY_ERRORS[error];
  const shake = error && freshError(key, errorText) ? ' shake' : '';
  const control = h('div', { class: 'row' },
    h('button', { class: `btn btn-secondary hotkey${recording ? ' recording' : ''}${error ? ' invalid' : ''}${shake}`, 'aria-label': HOTKEYS[key], onclick: () => (recording ? cancelRecording() : startRecording(key)) }, caps),
    value && !recording ? h('button', { class: 'btn btn-ghost btn-small', onclick: () => setHotkey(key, null) }, icon('x'), '清除') : null);
  return settingRow(title, control, error ? errorNote(key, errorText) : desc);
}

function renderSnip(page) {
  if (featureOff(page, 'snip')) return;
  page.append(h('div', { class: 'page-head' },
    featureTitle('snip'),
    h('button', { class: 'btn btn-primary', disabled: !state.coreRunning, onclick: () => invoke('send_core', { command: { cmd: 'snip' } }) }, icon('screenshot'), '截圖')));
  page.append(subSection('快捷鍵', h('div', { class: 'card' },
    hotkeyRow('snipKey'),
    hotkeyRow('pinKey', '截好的或剪貼簿的圖釘在最上層'),
    hotkeyRow('pinsHideKey', '再按一次叫回來'))));
  page.append(subSection('截進去的東西', h('div', { class: 'card' },
    settingRow('桌寵也截進去', configSwitch('snipPet', '桌寵也截進去')),
    settingRow('滑鼠游標也截進去', configSwitch('snipCursor', '滑鼠游標也截進去')))));
  page.append(subSection('存檔', h('div', { class: 'card' }, snipFolderRow())));
}

/** 快速存檔（Ctrl+Shift+S）的資料夾：沒挑過是圖片資料夾裡的 `quickSaveDirName`。「打開」放第一顆：存完最常做的是去找那張圖。 */
function snipFolderRow() {
  const dir = state.config.snipSaveDir;
  const pick = async () => {
    const picked = await invoke('pick_path', { folder: true, start: dir });
    if (!picked) return;
    state.config.snipSaveDir = picked;
    await saveConfig();
    render();
  };
  const reset = async () => {
    state.config.snipSaveDir = null;
    await saveConfig();
    render();
  };
  const open = () => invoke('open_quick_save_dir', { chosen: dir }).catch((e) => toast(`打不開：${e}`));
  return settingRow('快速存檔的資料夾',
    h('div', { class: 'row' },
      h('button', { class: 'btn btn-secondary', onclick: open }, icon('folder-open'), '打開'),
      h('button', { class: 'btn btn-ghost', onclick: pick }, icon('pencil'), '換資料夾'),
      dir ? h('button', { class: 'btn btn-ghost btn-small', onclick: reset }, icon('rotate-ccw'), '用預設') : null),
    dir ?? `圖片\\${state.quickSaveDirName}`);
}

// ---------- 頁面：連點 ----------
// 沒有「試試看」的按鈕：點的位置是滑鼠游標，在設定頁按下去只會點到設定頁自己。

function renderClicker(page) {
  if (featureOff(page, 'clicker')) return;
  const c = state.config;
  const set = async (key, value) => { c[key] = value; await saveConfig(); render(); };
  const [min, max] = state.clickerCountRange;
  const setCount = (e) => {
    const n = e.target.valueAsNumber;
    if (Number.isInteger(n)) set('clickerCount', Math.min(max, Math.max(min, n)));
    else render();
  };
  const [minMs, maxMs] = state.clickerIntervalMsRange;
  const setGap = (e) => {
    const ms = e.target.valueAsNumber;
    if (Number.isInteger(ms)) set('clickerIntervalMs', Math.min(maxMs, Math.max(minMs, ms)));
    else render();
  };
  // 選「分開兩個鍵」就直接錄停止的鍵；沒錄成、或停止的鍵清掉了，就是同一個鍵。
  const split = c.clickerStopKey != null || state.recording === 'clickerStopKey';
  const pickStop = (v) => {
    if (v === 'split' && !split) startRecording('clickerStopKey');
    if (v === 'same' && split) {
      cancelRecording();
      set('clickerStopKey', null);
    }
  };
  const withUnit = (input, unit) => h('div', { class: 'row' }, input, h('span', { class: 'input-unit' }, unit));
  page.append(h('div', { class: 'page-head' }, featureTitle('clicker')));
  page.append(subSection('快捷鍵', h('div', { class: 'card' },
    settingRow('開始和停止', segmented(CLICKER_STOP_CHOICES, split ? 'split' : 'same', pickStop)),
    hotkeyRow('clickerKey', null, split ? '開始' : '開始／停止'),
    split ? hotkeyRow('clickerStopKey', null, '停止') : null)));
  page.append(subSection('點法', h('div', { class: 'card' },
    settingRow('點哪一鍵', segmented(CLICKER_BUTTONS, c.clickerButton, (v) => set('clickerButton', v))),
    settingRow('點到什麼時候', segmented(CLICKER_MODES, c.clickerMode, (v) => set('clickerMode', v))),
    c.clickerMode === 'burst'
      ? settingRow('點幾次', withUnit(h('input', { class: 'input input-number', type: 'number', step: 1, min, max, value: c.clickerCount, 'aria-label': '點幾次', onchange: setCount }), '次'))
      : null,
    settingRow('每下間隔', withUnit(h('input', { class: 'input input-number', type: 'number', step: 1, min: minMs, max: maxMs, value: c.clickerIntervalMs, 'aria-label': '每下間隔', onchange: setGap }), '毫秒')))));
}

// ---------- 骨架 ----------

const PAGES = { reminders: renderReminders, pets: renderPets, gallery: renderGallery, windows: renderWindows, workspaces: renderWorkspaces, focus: renderFocus, relay: renderRelay, weather: renderWeather, snip: renderSnip, clicker: renderClicker, general: renderGeneral, 'pet-edit': renderPetEdit };
/** 不在側欄上的頁面算在哪一個分類底下。 */
const NAV_PARENT = { 'pet-edit': 'gallery' };

/** 控制項的名字：id，沒有就 aria-label，再沒有就它（或包著它的 label）上面的字。 */
const focusKey = (el) => el.id || el.getAttribute('aria-label') || (el.closest('label') ?? el).textContent.trim();

/** 重畫一塊畫面，鍵盤焦點留在同一個控制項上：用空白鍵勾一下、切一下之後，焦點不會掉到頁面最上面。
 * 同名的照順序對（兩套工作區裡都有「選 my-app」）。 */
function keepFocus(container, redraw) {
  const el = document.activeElement;
  const key = el && container.contains(el) ? focusKey(el) : '';
  const same = () => [...container.querySelectorAll(el.tagName)].filter((x) => focusKey(x) === key);
  const nth = key ? same().indexOf(el) : -1;
  redraw();
  if (key) same()[nth]?.focus({ preventScroll: true });
}

function render() {
  document.documentElement.dataset.theme = state.config.colorScheme;
  const nav = NAV_PARENT[state.page] || state.page;
  for (const b of document.querySelectorAll('.nav-item')) {
    if (b.dataset.page === nav) b.setAttribute('aria-current', 'page'); else b.removeAttribute('aria-current');
  }
  for (const [key, , pageId] of FEATURES) {
    document.querySelector(`.nav-item[data-page="${pageId}"]`).classList.toggle('off', !state.config.features[key]);
  }
  closeOpenMenu?.(false);
  const page = document.getElementById('page');
  beginErrors();
  keepFocus(page, () => {
    page.replaceChildren();
    PAGES[state.page](page);
  });
  endErrors();
  renderSubnav(nav);
}

// ---------- 側邊欄的子分類 ----------
// 目前這一頁的分段（`subSection`）列在側邊欄那一頁底下，點了捲過去；捲動時亮起正在看的那一段。

/** 分段少於這麼多就不列（只有一段的話，點頁面本身就到了）。 */
const SUBNAV_MIN = 2;
/** 分段的標題捲到離內容頂端這麼近（像素），就算在看這一段。 */
const SUBNAV_SPY_PX = 96;
/** 點過的子分類：照位置算的話，捲不到頂的最後幾段會亮成最後一段；使用者自己捲了才放掉。 */
let pinnedSub = null;

const subSections = () => [...document.querySelectorAll('#page section[data-sub]')];

/** 每次重畫頁面都會叫；分段跟上次一樣就沿用那組按鈕（不然亮著的那項每次都重新淡入，焦點也會掉）。 */
function renderSubnav(nav) {
  const titles = subSections().map((s) => s.dataset.sub);
  const old = document.querySelector('.subnav');
  const key = JSON.stringify([nav, titles]);
  if (old?.dataset.key === key) {
    spySub();
    return;
  }
  old?.remove();
  if (titles.length < SUBNAV_MIN) return;
  const parent = document.querySelector(`.nav-item[data-page="${nav}"]`);
  parent.after(h('div', { class: 'subnav', role: 'group', 'aria-label': parent.textContent.trim(), 'data-key': key },
    titles.map((title) => h('button', { type: 'button', class: 'subnav-item', 'data-sub': title, onclick: () => jumpToSub(title) }, title))));
  spySub();
}

function jumpToSub(title) {
  const section = subSections().find((s) => s.dataset.sub === title);
  if (!section) return;
  pinnedSub = title;
  section.scrollIntoView({ behavior: 'smooth', block: 'start' });
  spySub();
}

/** 亮起正在看的那一段：點過的那段；不然是標題已經捲到上面的最後一段，捲到底是最後一段，整頁放得下就是第一段。 */
function spySub() {
  const sections = subSections();
  if (sections.length < SUBNAV_MIN) return;
  const content = document.querySelector('.content');
  let current = sections.find((s) => s.dataset.sub === pinnedSub);
  if (!current) {
    const scrollable = content.scrollHeight > content.clientHeight;
    const atBottom = content.scrollTop + content.clientHeight >= content.scrollHeight - 1;
    const line = content.getBoundingClientRect().top + SUBNAV_SPY_PX;
    current = !scrollable ? sections[0]
      : atBottom ? sections.at(-1)
        : sections.filter((s) => s.getBoundingClientRect().top <= line).at(-1) ?? sections[0];
  }
  for (const b of document.querySelectorAll('.subnav-item')) {
    if (b.dataset.sub === current.dataset.sub) b.setAttribute('aria-current', 'location'); else b.removeAttribute('aria-current');
  }
}

/** 使用者自己捲（滾輪、拖捲軸、按鍵）就放掉點過的那段，改回照位置算。 */
function releasePinnedSub() {
  pinnedSub = null;
}

const isNavPage = (name) => Boolean(PAGES[name]) && !NAV_PARENT[name];

/** 上次停在哪一頁（只是方便，讀不到就開 `DEFAULT_PAGE`）。 */
function loadLastPage() {
  try {
    const page = localStorage.getItem(LAST_PAGE_KEY);
    return isNavPage(page) ? page : DEFAULT_PAGE;
  } catch {
    return DEFAULT_PAGE;
  }
}

async function go(name) {
  const next = isNavPage(name) ? name : DEFAULT_PAGE;
  // 換頁從頂端看起（同一頁重畫保留捲到的位置）。
  if (next !== state.page) {
    pinnedSub = null;
    document.querySelector('.content').scrollTop = 0;
    // 從別頁進圖鑑從頭看起；編輯完一隻回來還停在剛才找的地方。
    if (next === 'gallery' && state.page !== 'pet-edit') state.gallery = { query: '', filter: 'all', first: state.config.pet };
  }
  state.page = next;
  try { localStorage.setItem(LAST_PAGE_KEY, state.page); } catch { /* 存不了下次就開預設那頁 */ }
  if (state.page === 'windows') await refreshWindows();
  if (state.page === 'workspaces') await refreshWorkspaces();
  if (state.page === 'relay') {
    await refreshRelayLog();
    await markRelaySeen();
  }
  if (state.page === 'weather') {
    state.cwaKey.tail = await invoke('cwa_key_tail');
    await refreshForecast();
  }
  if (state.page === 'general' && state.autostart === null) state.autostart = await invoke('autostart_status').catch(() => false);
  if (state.page === 'general' && state.update === null) {
    // 「已經是最新版」「連不上」是之前哪一次查的結果看不出來，不顯示；還在查、已經下載好的才接著顯示。
    const u = await invoke('update_status');
    if (u && (u.state === 'ready' || UPDATE_BUSY.includes(u.state))) state.update = u;
  }
  render();
}

async function pollCore() {
  const running = await invoke('core_running');
  document.getElementById('core-banner').hidden = running;
  document.getElementById('brand-status').hidden = !running;
  if (running !== state.coreRunning) {
    state.coreRunning = running;
    render();
  }
  await refreshFocus();
}

/**
 * 畫面上的資料檔被別人改了（核心畫好範圍、換桌寵、傳話進來、記住視窗位置、查新版，或玩家往桌寵資料夾丟東西）：
 * `src/watch.rs` 發 `data-changed`，這裡重讀那一份，有變才重畫。名字跟 `watch::Kind` 一樣，每一個都要有。
 */
const RELOADERS = {
  config: async () => { state.config = await invoke('load_config'); },
  reminders: loadReminders,
  pets: async () => { state.pets = await invoke('list_pets'); },
  windows: refreshWindows,
  focus: refreshFocus,
  relay: async () => {
    await refreshRelayLog();
    if (state.page === 'relay') await markRelaySeen();
  },
  update: async () => { state.update = await invoke('update_status'); },
  workspaces: refreshWorkspaces,
  weather: refreshForecast,
  hotkeys: async () => {
    await refreshHotkeyStatus();
    if (state.page === 'snip') render();
  },
};

/** 桌寵那邊叫來的頁（`--page`，或已經開著時 `open-page` 事件）；沒指定就開上次那頁。叫到提醒頁的固定停在「提醒」分頁。 */
async function openPage(page) {
  const addReminder = page === ADD_REMINDER_PAGE;
  const addWorkspace = page === ADD_WORKSPACE_PAGE;
  if (addReminder || page === 'reminders') state.reminderTab = DEFAULT_REMINDER_TAB;
  // 天氣的框點進來：停在框講的那一天。
  if (page === 'weather' || page === WEATHER_TOMORROW_PAGE) state.weatherDay = page === WEATHER_TOMORROW_PAGE ? 'tomorrow' : 'today';
  if (page === WEATHER_TOMORROW_PAGE) page = 'weather';
  await go(addReminder ? 'reminders' : addWorkspace ? 'workspaces' : page || loadLastPage());
  // 正在編輯別的就不蓋掉。
  if (addReminder && !editor) openEditor(null);
  if (addWorkspace && !editor && canSaveWorkspace()) openCapture(null);
}

async function onDataChanged(kind) {
  const snapshot = () => JSON.stringify([state.config, state.file, state.pets, state.windows, state.workspaces, state.workspaceHints, state.relayLog, state.update, state.forecast]);
  const before = snapshot();
  await RELOADERS[kind]();
  if (snapshot() === before) return;
  updateBrand();
  render();
}

async function main() {
  applyTokens(await invoke('tokens'));
  const [config, constants, pets, initialPage, towns] = await Promise.all([invoke('load_config'), invoke('constants'), invoke('list_pets'), invoke('initial_page'), invoke('weather_towns')]);
  state.config = config;
  state.towns = towns;
  // 叫到提醒頁的，第一次畫畫面之前就定好分頁（不然先閃一下上次那個）；`openPage` 會再定一次。
  state.reminderTab = initialPage === 'reminders' || initialPage === ADD_REMINDER_PAGE ? DEFAULT_REMINDER_TAB : loadReminderTab();
  state.sizes = constants.sizes;
  state.petOpacityChoices = constants.petOpacityChoices;
  state.clickThroughHint = constants.clickThroughHint;
  state.activityChoices = constants.activityChoices;
  state.unblockLabels = constants.unblockLabels;
  state.defaultPet = constants.defaultPet;
  state.lunarMonths = constants.lunarMonths;
  state.lunarDays = constants.lunarDays;
  state.snoozeOptions = constants.snoozeOptions;
  state.snoozeMax = constants.snoozeMax;
  state.noticeSecsChoices = constants.noticeSecsChoices;
  state.relayKeepDaysChoices = constants.relayKeepDaysChoices;
  state.relayMaxEntriesChoices = constants.relayMaxEntriesChoices;
  state.version = constants.version;
  state.coreExe = constants.coreExe;
  state.workspacesMax = constants.workspacesMax;
  state.quickSaveDirName = constants.quickSaveDirName;
  state.hotkeyFeature = Object.fromEntries(constants.hotkeyFields);
  state.clickerCountRange = constants.clickerCountRange;
  state.clickerIntervalMsRange = constants.clickerIntervalMsRange;
  document.getElementById('app-version').textContent = constants.version;
  state.pets = pets;
  await loadReminders();
  await refreshHotkeyStatus();
  updateBrand();
  for (const b of document.querySelectorAll('.nav-item')) b.addEventListener('click', () => go(b.dataset.page));
  const content = document.querySelector('.content');
  content.addEventListener('scroll', spySub, { passive: true });
  for (const type of ['wheel', 'pointerdown', 'keydown']) content.addEventListener(type, releasePinnedSub, { passive: true });
  document.getElementById('drawer-backdrop').addEventListener('click', closeEditor);
  // 下拉選單點開時焦點在選項上：那時的 Esc 只關清單，不關整個面板。
  document.addEventListener('keydown', (e) => { if (e.key === 'Escape' && editor && !e.target.closest('option')) closeEditor(); });
  // 下拉選單的清單：滑鼠移到哪一項焦點就跟過去，同一時間只亮一項（同 `menuButton`）。
  // 用 pointermove：方向鍵換項時清單會在不動的滑鼠底下捲，不能算滑鼠移過去。
  document.addEventListener('pointermove', (e) => {
    const option = e.target.closest('option');
    if (option && option !== document.activeElement) option.focus({ preventScroll: true });
  });
  document.getElementById('start-core').addEventListener('click', async () => { await invoke('start_core'); setTimeout(pollCore, 800); });
  // 切到別的視窗時，滑鼠移開範圍那一列的通知收不到：框一起收掉。
  window.addEventListener('blur', () => previewArea());
  const missing = constants.watched.filter((k) => !RELOADERS[k]);
  if (missing.length) throw new Error(`RELOADERS missing ${missing.join(', ')}`);
  await window.__TAURI__.event.listen('data-changed', (e) => onDataChanged(e.payload));
  await window.__TAURI__.event.listen('open-page', (e) => openPage(e.payload));
  await window.__TAURI__.event.listen('hotkey-recorded', (e) => onHotkeyRecorded(e.payload));
  await pollCore();
  await openPage(initialPage);
  setInterval(pollCore, CORE_POLL_MS);
  setInterval(refreshSavedLabels, SAVED_LABEL_REFRESH_MS);
  setInterval(tickPlayers, PLAYER_TICK_MS);
}

main();
