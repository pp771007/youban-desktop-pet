// 設定畫面的驗收測試（settings.test.mjs）與截圖工具（shoot.mjs）共用：
// 把 ui/ 架成本機網站、Tauri 的 invoke 換成記憶體裡的假後端、設計參數。

import { fileURLToPath, pathToFileURL } from 'node:url';
import { createServer } from 'node:http';
import { readFile } from 'node:fs/promises';
import path from 'node:path';

const here = path.dirname(fileURLToPath(import.meta.url));
const uiDir = path.join(here, '..', 'ui');
const MIME = { '.html': 'text/html; charset=utf-8', '.js': 'text/javascript', '.css': 'text/css', '.svg': 'image/svg+xml' };

// 用 http 而不是 file://：CSS 遮罩圖（圖示）要同源才會載入，file:// 沒有來源會被擋掉。
export async function serveUi() {
  const server = createServer(async (req, res) => {
    try {
      const file = path.join(uiDir, decodeURIComponent(new URL(req.url, 'http://x').pathname));
      if (!file.startsWith(uiDir)) throw new Error('outside ui');
      const body = await readFile(file.endsWith(path.sep) ? path.join(file, 'index.html') : file);
      res.writeHead(200, { 'content-type': MIME[path.extname(file)] || 'application/octet-stream' });
      res.end(body);
    } catch {
      res.writeHead(404);
      res.end();
    }
  });
  await new Promise((r) => server.listen(0, '127.0.0.1', r));
  return { url: `http://127.0.0.1:${server.address().port}/index.html`, close: () => server.close() };
}

export const tokens = (await import(pathToFileURL(path.join(here, '..', '..', '..', 'design', 'tokens.json')).href, { with: { type: 'json' } })).default;

// 假後端：跟 src/main.rs 的指令同名同參數。
export function mockBackend(tokens) {
  // 整個函式會被送進頁面裡跑，用到的東西都要寫在裡面（同 petkit::anniversary::LUNAR_MONTHS / LUNAR_DAYS）。
  // 同 petkit::config::HOTKEY_FIELDS。
  const HOTKEY_FIELDS = [['snipKey', 'snip'], ['pinKey', 'snip'], ['pinsHideKey', 'snip'], ['clickerKey', 'clicker'], ['clickerStopKey', 'clicker']];
  const ownClash = (config, field, text) => HOTKEY_FIELDS.map(([f]) => f).find((f) => f !== field && config[f] === text);
  const LUNAR_MONTHS = ['正月', '二月', '三月', '四月', '五月', '六月', '七月', '八月', '九月', '十月', '十一月', '十二月'];
  const LUNAR_DAYS = ['初一', '初二', '初三', '初四', '初五', '初六', '初七', '初八', '初九', '初十', '十一', '十二', '十三', '十四', '十五', '十六', '十七', '十八', '十九', '二十', '廿一', '廿二', '廿三', '廿四', '廿五', '廿六', '廿七', '廿八', '廿九', '三十'];
  const db = {
    config: { pet: 'capybara', sizeDip: 128, sleepAfterSecs: 300, activity: 'normal', roam: 'screen', talk: 'sometimes', standOnWindows: true, hideInFullscreen: true, petOpacity: 100, clickThrough: false, reminderSound: true, remindInFullscreen: false, snoozeMinutes: [5, 15, 60], noticeSecs: 15, autoUpdate: true, announceNewWindows: true, announceRestore: true, restReminder: true, restEveryMinutes: 50, restStyle: 'notice', focusMinutes: 25, shortBreakMinutes: 5, longBreakMinutes: 15, focusRoundsBeforeLong: 4, focusAutoContinue: true, focusStyle: 'notice', focusCountdown: 'always', allowedArea: null, forbiddenAreas: [{ left: 100, top: 900, right: 700, bottom: 1040 }], weatherTown: '', weatherToday: true, weatherTodayAt: '08:30', weatherTomorrow: true, weatherTomorrowAt: '20:00', weatherStyle: 'notice', weatherSource: 'openMeteo', relayKeepDays: 7, relayMaxEntries: 200, snipKey: 'F1', pinKey: 'F3', pinsHideKey: 'Shift+F3', snipPet: true, snipCursor: false, clickerKey: 'F4', clickerButton: 'left', clickerMode: 'burst', clickerStopKey: null, clickerCount: 10, clickerIntervalMs: 100, features: { reminders: true, windowRestore: true, workspaces: true, focus: true, relay: true, weather: false, snip: true, clicker: false } },
    // 氣象署授權碼（真的存在 Windows 認證管理員）。
    cwaKey: null,
    // 工作區：一個程式、一個 Claude、一個開在 Claude 那個視窗裡的命令列分頁。
    workspaces: {
      list: [{
        id: 'work', name: '上班', items: [
          { id: 'np', kind: 'app', title: '記事本', exe: 'C:\\Windows\\notepad.exe', args: '', cwd: '', left: 0, top: 0, width: 800, height: 600, state: 'minimized' },
          { id: 'cl', kind: 'claude', title: 'my-app', folder: 'D:\\Repos\\my-app', resume: 'latest', session: 's-old', args: '', shell: 'powershell.exe', tabOf: null, left: 800, top: 0, width: 1100, height: 1000, state: 'maximized' },
          { id: 'sh', kind: 'shell', title: '建置', folder: 'D:\\Repos\\my-app', shell: 'cmd.exe', tabOf: 'cl', left: 800, top: 0, width: 1100, height: 1000, state: 'normal' },
        ],
      }],
    },
    // 核心追到的：Claude 最後那場、命令列最後的資料夾（petsettings::workspaces::Hints；`saved` 在 workspace_hints 裡算）。
    workspaceHints: { sessions: { cl: { id: 's-new', title: '修登入' } }, folders: { sh: 'D:\\Repos\\my-app\\src' } },
    // 「存下目前的視窗」掃到的（petkit::workspace::Capture）：記事本這套已經有了，小算盤沒有；
    // 上班那套的 Claude 還開著（核心認出它就是 cl），同一個終端機視窗裡又開了一個 Claude 分頁 undead。
    captured: {
      items: [
        { id: 'c-np', kind: 'app', title: '記事本', exe: 'C:\\Windows\\notepad.exe', args: '', cwd: '', left: 10, top: 20, width: 700, height: 500, state: 'normal' },
        { id: 'c-calc', kind: 'app', title: '小算盤', exe: 'C:\\Windows\\calc.exe', args: '', cwd: '', left: 50, top: 60, width: 320, height: 500, state: 'normal' },
        { id: 'c-cl', kind: 'claude', title: 'my-app', folder: 'D:\\Repos\\my-app', resume: 'latest', session: 's-new', args: '', shell: 'powershell.exe', tabOf: null, left: 800, top: 0, width: 1100, height: 1000, state: 'maximized' },
        { id: 'c-undead', kind: 'claude', title: 'undead', folder: 'D:\\Repos\\undead', resume: 'latest', session: 's-undead', args: '', shell: 'powershell.exe', tabOf: 'c-cl', left: 800, top: 0, width: 1100, height: 1000, state: 'maximized' },
      ],
      same: { 'c-cl': ['cl'] },
    },
    file: {
      reminders: [
        { id: 'a', title: '喝水', enabled: true, time: '14:00', repeat: { kind: 'daily' }, holiday: 'normal', startDate: '2026-01-01' },
        { id: 'b', title: '繳卡費', enabled: false, time: '10:30', repeat: { kind: 'monthly', rule: { kind: 'day', day: 25 } }, holiday: 'prevWorkday', startDate: '2026-01-01' },
      ],
      anniversaries: [
        { id: 'mom', title: '媽媽生日', enabled: true, date: { calendar: 'lunar', month: 3, day: 5, leap: false }, year: 1966, alerts: [{ daysBefore: 3, time: '09:00' }, { daysBefore: 0, time: '09:00' }] },
      ],
      dayOverrides: {},
    },
    relayLog: {
      seenUntil: null,
      entries: [
        { key: '#1', title: '備份跑完了', detail: null, from: null, at: '2026-11-24T08:30:00', style: 'notice', done: false },
        { key: '#2', title: 'PR 等你審', detail: '有 2 則新留言', from: 'Claude', at: '2026-11-24T09:00:00', style: 'confirm', done: false },
        { key: '#3', title: '建置完成', detail: null, from: 'Claude', at: '2026-11-24T09:05:00', style: 'notice', done: false },
        { key: '#4', title: '部署到測試站失敗：資料庫連線逾時，重試三次都一樣，請檢查 C:\\deploy\\config\\production.settings.json 裡的連線字串', detail: null, from: 'Claude', at: '2026-11-24T09:06:00', style: 'notice', done: false },
      ],
    },
    calls: [],
    running: true,
    // 柚伴註冊不到的快捷鍵（核心寫的 hotkeys.json）。
    hotkeyStatus: [],
    // 上一次（很久以前）查的結果還留在檔案裡。
    updateSteps: [{ state: 'upToDate' }],
  };
  const png = 'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+ip1sAAAAASUVORK5CYII=';
  db.pets = [{ id: 'capybara', name: '水豚', image: png, editable: false, days: 12 }, { id: 'capybara-side', name: '水豚（側面）', image: png, editable: false, days: 0 }, { id: 'dolphin', name: '海豚', image: png, editable: false, days: 0, download: true }];
  const allStates = ['idle', 'walk', 'drag', 'fall', 'sleep', 'notify', 'blink', 'happy', 'sit', 'land', 'yawn', 'wake', 'talk', 'hop', 'look', 'doze', 'climb', 'dizzy', 'eat'];
  db.actions = { groups: [{ state: 'idle', variant: 'default', frames: [png] }], fps: Object.fromEntries(allStates.map((s) => [s, 8])), defaultFps: Object.fromEntries(allStates.map((s) => [s, 8])) };
  // `src/watch.rs` 看到檔案變了發的通知；跟真的一樣晚一點才到，連續變幾次就發幾次。
  const listeners = {};
  const DATA_CHANGED_DELAY_MS = 30;
  const dataChanged = (kind, times = 1) => {
    for (let i = 1; i <= times; i += 1) {
      setTimeout(() => (listeners['data-changed'] || []).forEach((cb) => cb({ payload: kind })), DATA_CHANGED_DELAY_MS * i);
    }
  };
  // 模擬後端慢：`db.hold(name)` 之後那個指令卡住，`db.release(name)` 才回。
  // 同一個指令可能同時有好幾個在等（抽屜要圖示時，頁面自己也在重讀），放行時全部都要回。
  const holds = {};
  const held = (name) => (holds[name] ? new Promise((resolve) => { holds[name].push(resolve); }) : null);
  db.hold = (name) => { holds[name] = []; };
  db.release = (name) => {
    const waiting = holds[name] ?? [];
    delete holds[name];
    for (const resolve of waiting) resolve();
  };
  const handlers = {
    initial_page: () => null,
    tokens: () => tokens,
    constants: () => ({ sizes: [96, 128, 176], petOpacityChoices: [[100, '不透明'], [70, '淡一點'], [45, '半透明'], [25, '很淡']], clickThroughHint: '按住 Ctrl 就點得到牠', activityChoices: [['lively', '活潑'], ['normal', '普通'], ['calm', '安靜']], unblockLabels: { title: '不擋路', clickThrough: '滑鼠穿透', opacity: '透明度', activity: '活潑程度' }, defaultPet: 'capybara', version: '0.1.0', lunarMonths: LUNAR_MONTHS, lunarDays: LUNAR_DAYS, snoozeOptions: [1, 2, 3, 5, 10, 15, 20, 30, 45, 60, 90, 120, 180, 240].map((m) => [m, m >= 60 && m % 60 === 0 ? `${m / 60} 小時` : `${m} 分鐘`]), snoozeMax: 6, noticeSecsChoices: [5, 10, 15, 30, 60], relayKeepDaysChoices: [1, 3, 7, 30], relayMaxEntriesChoices: [50, 100, 200, 500], coreExe: 'C:\\Pets\\Youban.exe', watched: ['config', 'reminders', 'pets', 'windows', 'focus', 'relay', 'update', 'workspaces'], workspacesMax: 9, quickSaveDirName: '柚伴截圖', hotkeyFields: HOTKEY_FIELDS, clickerCountRange: [1, 100], clickerIntervalMsRange: [0, 3600000] }),
    // 真的換算在 Rust（petkit::anniversary 有測）；這裡只回固定的「下一次在 2027/4/11、還有 12 天」。
    anniversary_info: ({ anniversary: a }) => ({
      label: a.date.calendar === 'lunar' ? `農曆${a.date.leap ? '閏' : ''}${LUNAR_MONTHS[a.date.month - 1]}${LUNAR_DAYS[a.date.day - 1]}` : `國曆 ${a.date.month}/${a.date.day}`,
      upcoming: [2027, 2028, 2029].map((y, i) => ({ date: `${y}-04-${11 + i}`, nth: a.year ? y - a.year : null })),
      daysLeft: 12,
    }),
    // 撞鍵的規則在 Rust（petkit::config::Config::hotkey_clash，有測，關著的功能的鍵不算）；這裡只比有沒有一樣的。
    // 真的會向 Windows 試註冊一次（petkit::hotkey::available）；這裡 F2 當成被別的程式用走。
    check_hotkey: ({ config, field, text }) => {
      const other = ownClash(config, field, text);
      if (other) throw { reason: 'own', with: other };
      if (text === 'F2') throw { reason: 'taken' };
      if (/^(Shift\+)?[A-Z0-9]$/.test(text)) throw { reason: 'typing' };
      return text;
    },
    feature_turned_on: ({ config, feature }) => {
      const clashes = {};
      for (const [field] of HOTKEY_FIELDS.filter(([, f]) => f === feature)) {
        const other = config[field] && ownClash(config, field, config[field]);
        if (other) { clashes[field] = other; config[field] = null; }
      }
      const taken = HOTKEY_FIELDS.filter(([field, f]) => f === feature && config[field] === 'F2').map(([field]) => config[field]);
      return { config, clashes, taken };
    },
    hotkey_status: () => [...db.hotkeyStatus],
    // 真的會掛鍵盤攔截（src/hotkey_record.rs）；測試用 `__mock.emit('hotkey-recorded', …)` 當成按了鍵。
    record_hotkey_start: () => { db.calls.push({ cmd: 'record_hotkey_start' }); },
    record_hotkey_stop: () => { db.calls.push({ cmd: 'record_hotkey_stop' }); },
    load_config: () => structuredClone(db.config),
    save_config: ({ config }) => { db.config = structuredClone(config); },
    load_reminders: () => structuredClone(db.file),
    save_reminders: ({ file }) => { db.file = structuredClone(file); },
    official_days: () => [
      { date: '2026-12-25', kind: 'holiday', note: '行憲紀念日' },
      { date: '2027-01-01', kind: 'holiday', note: '開國紀念日' },
      { date: '2027-02-20', kind: 'workday', note: '補行上班' },
      { date: '2027-10-25', kind: 'holiday', note: '臺灣光復暨金門古寧頭大捷紀念日' },
    ],
    preview: ({ reminder }) => {
      if (reminder.holiday === 'skip') {
        return [{ kind: 'skipped', date: '2027-01-01', note: '開國紀念日' }, { kind: 'fire', at: '2027-01-04T09:00:00', movedFrom: null, note: null }];
      }
      return [{ kind: 'fire', at: '2027-03-02T09:00:00', movedFrom: null, note: null }, { kind: 'fire', at: '2027-03-03T09:00:00', movedFrom: '2027-02-28', note: null }];
    },
    list_pets: () => db.pets.map((p) => ({ ...structuredClone(p), species: p.name, name: db.config.petNames?.[p.id]?.trim() || p.name })),
    import_preview: ({ data }) => { if (!data.startsWith('data:image/')) throw '讀不懂這張圖'; return [png, png, png, png]; },
    create_pet: ({ name }) => { db.pets.push({ id: 'my-1', name, image: png, editable: true, days: 0 }); return 'my-1'; },
    pet_actions: () => structuredClone(db.actions),
    add_frames: ({ state, variant, images }) => {
      db.calls.push({ cmd: 'add_frames', state, variant, count: images.length });
      let g = db.actions.groups.find((x) => x.state === state && x.variant === variant);
      if (!g) db.actions.groups.push(g = { state, variant, frames: [] });
      g.frames.push(...images.map(() => png));
      return structuredClone(db.actions);
    },
    remove_frame: ({ state, variant, index }) => { db.actions.groups.find((x) => x.state === state && x.variant === variant).frames.splice(index, 1); return structuredClone(db.actions); },
    move_frame: ({ state, from, to }) => { db.calls.push({ cmd: 'move_frame', state, from, to }); return structuredClone(db.actions); },
    set_action_speed: ({ state, fps }) => { db.calls.push({ cmd: 'set_action_speed', state, fps }); db.actions.fps[state] = fps ?? db.actions.defaultFps[state]; return structuredClone(db.actions); },
    example_frames: () => [png, png],
    save_example: ({ state }) => { db.calls.push({ cmd: 'save_example', state }); },
    delete_pet: ({ id }) => { db.pets = db.pets.filter((p) => p.id !== id); },
    remove_pet_download: ({ id }) => { db.calls.push({ cmd: 'remove_pet_download', id }); Object.assign(db.pets.find((p) => p.id === id), { download: true, removable: false }); },
    // 測試自己決定下載什麼時候結束、成不成功（`finishDownload(true / false)`）。
    download_pet: ({ id }) => new Promise((resolve, reject) => {
      db.finishDownload = (ok) => {
        db.finishDownload = null;
        if (!ok) { reject(new Error('offline')); return; }
        Object.assign(db.pets.find((p) => p.id === id), { download: false, removable: true });
        resolve();
      };
    }),
    ai_kit_url: () => 'https://example.com/ai-pet-kit.zip',
    save_ai_kit: () => new Promise((resolve, reject) => {
      db.finishKit = (ok) => { db.finishKit = null; if (ok) resolve(); else reject(new Error('offline')); };
    }),
    window_layout: () => [{ id: 4242, title: '記事本', exe: 'notepad.exe', left: 100, top: 50, width: 800, height: 600 }],
    core_running: () => db.running,
    send_core: ({ command }) => {
      db.calls.push(command);
      // 核心查新版（send_core 跟真的一樣做完才回來）：每讀一次進度往前走一步，停在最後一個。
      if (command.cmd === 'checkUpdate') {
        db.updateSteps = [{ state: 'checking' }, { state: 'downloading', version: '0.2.0' }, { state: 'ready', version: '0.2.0' }];
        dataChanged('update', 2);
      }
      // 核心畫好範圍會寫進設定檔，設定程式是看到檔案變了才知道（src/watch.rs）。
      if (command.cmd === 'drawArea' && command.kind === 'forbidden') {
        db.config.forbiddenAreas.push({ left: 200, top: 200, right: 500, bottom: 400 });
        dataChanged('config');
      }
      if (command.cmd === 'focusStart') db.focusStopLabel = '停止專注（還剩 25 分）';
      if (command.cmd === 'focusStop') db.focusStopLabel = null;
      // 傳話紀錄：跟 petkit::relay_log 一樣（清除留著還沒按完成的確認框）。
      const waiting = (e) => e.style === 'confirm' && !e.done;
      if (command.cmd === 'relayLogSeen') db.relayLog.seenUntil = '2026-11-24T23:59:00';
      if (command.cmd === 'relayDone') for (const e of db.relayLog.entries) if (e.key === command.key) e.done = true;
      if (command.cmd === 'relayLogClear') db.relayLog.entries = db.relayLog.entries.filter((e) => waiting(e) || ('from' in command && e.from !== command.from));
    },
    load_relay_log: () => structuredClone(db.relayLog),
    focus_stop_label: () => db.focusStopLabel ?? null,
    update_status: () => (db.updateSteps.length > 1 ? db.updateSteps.shift() : db.updateSteps[0] ?? null),
    apply_update: () => { db.calls.push({ cmd: 'apply_update' }); },
    start_core: () => { db.running = true; },
    open_pets_dir: () => { db.calls.push({ cmd: 'open_pets_dir' }); },
    open_quick_save_dir: ({ chosen }) => { db.calls.push({ cmd: 'open_quick_save_dir', chosen: chosen ?? null }); },
    autostart_status: () => false,
    set_autostart: ({ on }) => { if (on) throw '寫不進登錄（存取被拒）'; },
    weather_towns: () => [{ code: '63000010', county: '臺北市', name: '松山區' }, { code: '63000020', county: '臺北市', name: '信義區' }, { code: '66000060', county: '臺中市', name: '西屯區' }],
    // 核心抓好的快取（真的在 Rust 裡切成今天、明天）：今天下午兩點起晴、明天下午下雨。
    // 明天的降雨照 Open-Meteo 的樣子是逐小時、不湊整的數字，連著幾格 2～3 位數（標數字最擠的情況）。
    // `forecastError` 設成 `FetchError` 的值就模擬一次都沒抓到。
    weather_forecast: ({ town }) => {
      if (!town) return null;
      const pad = (n) => String(n).padStart(2, '0');
      const RAINY_HOURS = { 3: 4, 12: 23, 13: 100, 14: 70, 15: 95, 16: 57, 17: 41 };
      const hours = (date, from, rainy) => Array.from({ length: 24 - from }, (_, i) => {
        const hr = from + i;
        const wet = rainy && hr >= 13 && hr <= 17;
        return { at: `${date}T${pad(hr)}:00:00`, temp: 16 + Math.min(hr, 14) / 2, rainChance: rainy ? RAINY_HOURS[hr] ?? 0 : 0, sky: wet ? 'rain' : rainy ? 'cloudy' : 'clear' };
      });
      if (db.forecastError) return { fetchedAt: null, error: db.forecastError, today: { summary: null, hours: [] }, tomorrow: { summary: null, hours: [] } };
      return {
        fetchedAt: '2026-12-01T13:05:00',
        error: null,
        today: { summary: { sky: 'clear', min: 21, max: 23, rainChance: 0 }, hours: hours('2026-12-01', 14, false) },
        tomorrow: { summary: { sky: 'rain', min: 19, max: 23, rainChance: 70 }, hours: hours('2026-12-02', 0, true) },
      };
    },
    cwa_key_tail: () => (db.cwaKey ? db.cwaKey.slice(-4) : null),
    // 真的會先拿去氣象署試一次；這裡「bad」當成氣象署說不對。
    set_cwa_key: ({ key }) => { if (key.trim() === 'bad') throw '授權碼不對，再複製一次看看'; db.cwaKey = key.trim(); return true; },
    clear_cwa_key: () => { db.cwaKey = null; },
    open_cwa_site: () => { db.calls.push({ cmd: 'open_cwa_site' }); },
    // `locateError` 設成 `LocateError` 的值就模擬定位失敗。
    locate_town: () => { if (db.locateError) throw db.locateError; return '66000060'; },
    open_location_settings: () => { db.calls.push({ cmd: 'open_location_settings' }); },
    load_workspaces: () => structuredClone(db.workspaces),
    save_workspaces: ({ list }) => { db.workspaces = structuredClone(list); },
    workspace_hints: () => {
      const saved = db.workspaces.list.filter((w) => w.savedAt).map((w) => [w.id, '剛剛']);
      return { ...structuredClone(db.workspaceHints), saved: Object.fromEntries(saved) };
    },
    // 拿得到圖示的只有記事本（真的向系統要，見 src/app_icons.rs）。
    workspace_icons: async ({ items }) => {
      await held('icons');
      return Object.fromEntries(items.filter((i) => i.exe?.endsWith('notepad.exe')).map((i) => [i.id, png]));
    },
    // 核心掃之前先認領一次，綁定有變就寫 workspace-state.json，畫面會跟著重讀工作區（抽屜還開著）。
    // `captureError` 設了就模擬核心一直沒掃完（src/workspaces.rs 等太久回的錯）。
    capture_windows: async () => {
      await held('capture');
      if (db.captureError) throw db.captureError;
      dataChanged('workspaces');
      return structuredClone(db.captured);
    },
    claude_sessions: () => [{ id: 's-new', title: '修登入', when: '3 小時前' }, { id: 's-old', title: '', when: '12/1' }],
    pick_path: ({ folder }) => (folder ? 'D:\\Repos\\other' : 'C:\\Tools\\tool.exe'),
  };
  // 後端主動發的事件（例：`src/watch.rs` 的 open-page）。
  db.emit = (name, payload) => (listeners[name] || []).forEach((cb) => cb({ payload }));
  window.__mock = db;
  window.__TAURI__ = {
    core: {
      invoke: async (cmd, args) => {
        if (!handlers[cmd]) throw new Error(`no mock for ${cmd}`);
        return handlers[cmd](args || {});
      },
    },
    event: {
      listen: async (name, cb) => { (listeners[name] ||= []).push(cb); return () => {}; },
    },
  };
}
