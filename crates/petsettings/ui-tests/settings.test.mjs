// 設定畫面的驗收測試：用無頭瀏覽器開 ui/index.html，Tauri 的 invoke 換成記憶體裡的假後端。
// 跑法：node crates/petsettings/ui-tests/settings.test.mjs [截圖資料夾]
// （playwright 裝在這個資料夾或任何上層的 node_modules 都可以，node 會往上層找。）

import { chromium } from 'playwright';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { createServer } from 'node:http';
import { readFile } from 'node:fs/promises';
import path from 'node:path';

const here = path.dirname(fileURLToPath(import.meta.url));
const uiDir = path.join(here, '..', 'ui');
const MIME = { '.html': 'text/html; charset=utf-8', '.js': 'text/javascript', '.css': 'text/css', '.svg': 'image/svg+xml' };

// 用 http 而不是 file://：CSS 遮罩圖（圖示）要同源才會載入，file:// 沒有來源會被擋掉。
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
const pageUrl = `http://127.0.0.1:${server.address().port}/index.html`;
const shotDir = process.argv[2];
const tokens = (await import(pathToFileURL(path.join(here, '..', '..', '..', 'design', 'tokens.json')).href, { with: { type: 'json' } })).default;

// 假後端：跟 src/main.rs 的指令同名同參數。
function mockBackend(tokens) {
  // 整個函式會被送進頁面裡跑，用到的東西都要寫在裡面（同 petkit::anniversary::LUNAR_MONTHS / LUNAR_DAYS）。
  // 同 petkit::config::HOTKEY_FIELDS。
  const HOTKEY_FIELDS = [['snipKey', 'snip'], ['pinKey', 'snip'], ['pinsHideKey', 'snip'], ['clickerKey', 'clicker'], ['clickerStopKey', 'clicker']];
  const ownClash = (config, field, text) => HOTKEY_FIELDS.map(([f]) => f).find((f) => f !== field && config[f] === text);
  const LUNAR_MONTHS = ['正月', '二月', '三月', '四月', '五月', '六月', '七月', '八月', '九月', '十月', '十一月', '十二月'];
  const LUNAR_DAYS = ['初一', '初二', '初三', '初四', '初五', '初六', '初七', '初八', '初九', '初十', '十一', '十二', '十三', '十四', '十五', '十六', '十七', '十八', '十九', '二十', '廿一', '廿二', '廿三', '廿四', '廿五', '廿六', '廿七', '廿八', '廿九', '三十'];
  const db = {
    config: { pet: 'capybara', sizeDip: 128, sleepAfterSecs: 300, activity: 'normal', roam: 'screen', talk: 'sometimes', standOnWindows: true, hideInFullscreen: true, reminderSound: true, remindInFullscreen: false, snoozeMinutes: [5, 15, 60], noticeSecs: 15, autoUpdate: true, announceNewWindows: true, announceRestore: true, restReminder: true, restEveryMinutes: 50, restStyle: 'notice', focusMinutes: 25, shortBreakMinutes: 5, longBreakMinutes: 15, focusRoundsBeforeLong: 4, focusAutoContinue: true, focusStyle: 'notice', focusCountdown: 'always', allowedArea: null, forbiddenAreas: [{ left: 100, top: 900, right: 700, bottom: 1040 }], weatherTown: '', weatherToday: true, weatherTodayAt: '08:30', weatherTomorrow: true, weatherTomorrowAt: '20:00', weatherStyle: 'notice', weatherSource: 'openMeteo', relayKeepDays: 7, relayMaxEntries: 200, snipKey: 'F1', pinKey: 'F3', pinsHideKey: 'Shift+F3', snipPet: true, snipCursor: false, clickerKey: 'F4', clickerButton: 'left', clickerMode: 'burst', clickerStopKey: null, clickerCount: 10, clickerIntervalMs: 100, features: { reminders: true, windowRestore: true, workspaces: true, focus: true, relay: true, weather: false, snip: true, clicker: false } },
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
    // 核心追到的：Claude 最後那場、命令列最後的資料夾（petsettings::workspaces::Hints）。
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
  const allStates = ['idle', 'walk', 'drag', 'fall', 'sleep', 'notify', 'blink', 'happy', 'sit', 'land', 'yawn', 'wake', 'talk', 'hop', 'look', 'doze', 'climb', 'dizzy'];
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
  const holds = {};
  const held = (name) => (holds[name] ? new Promise((resolve) => { holds[name] = resolve; }) : null);
  db.hold = (name) => { holds[name] = true; };
  db.release = (name) => {
    const resolve = holds[name];
    holds[name] = false;
    if (typeof resolve === 'function') resolve();
  };
  const handlers = {
    initial_page: () => null,
    tokens: () => tokens,
    constants: () => ({ sizes: [96, 128, 176], defaultPet: 'capybara', version: '0.1.0', lunarMonths: LUNAR_MONTHS, lunarDays: LUNAR_DAYS, snoozeOptions: [1, 2, 3, 5, 10, 15, 20, 30, 45, 60, 90, 120, 180, 240].map((m) => [m, m >= 60 && m % 60 === 0 ? `${m / 60} 小時` : `${m} 分鐘`]), snoozeMax: 6, noticeSecsChoices: [5, 10, 15, 30, 60], relayKeepDaysChoices: [1, 3, 7, 30], relayMaxEntriesChoices: [50, 100, 200, 500], coreExe: 'C:\\Pets\\Youban.exe', watched: ['config', 'reminders', 'pets', 'windows', 'focus', 'relay', 'update', 'workspaces'], workspacesMax: 9, quickSaveDirName: '柚伴截圖', hotkeyFields: HOTKEY_FIELDS, clickerCountRange: [1, 100], clickerIntervalMsRange: [0, 3600000] }),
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
    workspace_hints: () => structuredClone(db.workspaceHints),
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
    claude_sessions: () => [{ id: 's-new', title: '修登入', modified: Date.parse('2026-12-03T10:00:00') }, { id: 's-old', title: '', modified: Date.parse('2026-12-01T10:00:00') }],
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

let failures = 0;
const check = (cond, label) => {
  console.log(`${cond ? 'PASS' : 'FAIL'} ${label}`);
  if (!cond) failures += 1;
};

const browser = await chromium.launch({ headless: true });
for (const scheme of ['light', 'dark']) {
  const ctx = await browser.newContext({ viewport: { width: 1000, height: 700 }, colorScheme: scheme, locale: 'zh-TW' });
  const page = await ctx.newPage();
  const errors = [];
  page.on('pageerror', (e) => errors.push(e.message));
  await page.addInitScript(mockBackend, tokens);
  // 下面從提醒頁開始測；沒停過的話第一次會開桌寵頁
  await page.addInitScript(() => localStorage.setItem('lastPage', 'reminders'));
  await page.goto(pageUrl);
  await page.waitForSelector('.list-row');

  if (scheme === 'light') {
    // 清單：啟用的排前面、暫停的淡掉、顯示重複規則與假日規則
    const rows = await page.locator('.card.list').first().locator('.list-row').allInnerTexts();
    check(rows[0].includes('喝水') && rows[0].includes('每天'), 'enabled reminder listed first with repeat summary');
    check(rows[1].includes('已暫停') && rows[1].includes('遇假日提前'), 'paused reminder shows paused and holiday policy');
    // 休息提醒的設定都在提醒頁；提醒音這類所有框共用的在一般頁，提醒頁底下一行連過去
    await page.getByRole('button', { name: '30 分' }).click();
    check(await page.evaluate(() => window.__mock.config.restEveryMinutes) === 30, 'rest reminder interval writes config');
    const restCard = page.locator('.section', { hasText: '休息提醒' });
    await restCard.locator('.setting', { hasText: '跳出方式' }).getByRole('button', { name: '要按完成' }).click();
    check(await page.evaluate(() => window.__mock.config.restStyle) === 'confirm', 'rest reminder card style writes config');
    check(!(await page.getByRole('checkbox', { name: '提醒音' }).count()) && await page.locator('.tab-foot').getByText('提醒音').isVisible(), 'shared box settings live on the general page, the reminders page points there');
    await page.getByRole('checkbox', { name: '休息提醒' }).click({ force: true });
    check(await page.evaluate(() => window.__mock.config.restReminder) === false && !(await page.getByText('連續用多久').isVisible()) && !(await restCard.getByText('跳出方式').isVisible()), 'turning the rest reminder off hides its options');
    await page.locator('.tab-foot').getByRole('button', { name: '去設定' }).click();
    await page.waitForFunction(() => state.page === 'general');
    check(await page.locator('section[data-sub="跳出來的框"]').isVisible() && await page.locator('.subnav [aria-current]').innerText() === '跳出來的框', 'the link opens the shared box settings');
    await page.locator('.nav-item[data-page="reminders"]').click();
    await page.waitForSelector('.list-row');

    // 新增：沒填內容不能存；工作日沒有「遇到假日」；存檔寫出正確的 JSON
    await page.getByRole('button', { name: '新增提醒' }).first().click();
    await page.waitForSelector('.drawer.open');
    // 抽屜打開後焦點會稍晚才落到「提醒內容」：先等它，不然後面打字打到一半焦點被搶走。
    await page.waitForFunction(() => document.activeElement?.id === 'title');
    check(await page.locator('#save-btn').isDisabled(), 'save disabled until title filled');
    await page.locator('#title').fill('站起來走走');
    check(await page.locator('#save-btn').isEnabled(), 'save enabled after title');
    // 時間一個鍵一個鍵打：打到一半欄位不能被換掉（打 30 不能變成 03）
    await page.locator('#time').focus();
    await page.keyboard.type('0930', { delay: 50 });
    const typedTime = await page.locator('#time').inputValue();
    check(typedTime.endsWith(':30'), `typing a time digit by digit keeps every digit (got ${typedTime})`);
    // 定時：開始時間跟結束時間、間隔放在同一塊（上面那格「時間」不出現）
    await page.getByRole('button', { name: '定時' }).click();
    check(await page.getByLabel('從幾點').isVisible() && await page.getByLabel('到幾點').isVisible() && !(await page.getByText('時間', { exact: true }).isVisible()), 'interval shows start and end time together');
    await page.getByRole('button', { name: '工作日' }).click();
    check(!(await page.getByText('遇到假日').isVisible()), 'workdays hides holiday policy');
    await page.getByRole('button', { name: '每週' }).click();
    await page.getByRole('button', { name: '星期一' }).click();
    await page.getByRole('button', { name: '星期三' }).click();
    await page.getByRole('button', { name: '跳過' }).click();
    await page.waitForSelector('.preview-row.skipped');
    check((await page.locator('.preview-row.skipped').innerText()).includes('開國紀念日'), 'preview marks skipped holiday');
    if (shotDir) await page.screenshot({ path: path.join(shotDir, 'settings-edit-light.png') });
    await page.locator('#save-btn').click();
    await page.waitForSelector('.drawer:not(.open)');
    const saved = await page.evaluate(() => window.__mock.file.reminders.find((r) => r.title === '站起來走走'));
    check(saved && saved.repeat.kind === 'weekly' && saved.holiday === 'skip' && saved.repeat.days.length >= 1, 'new reminder saved with weekly + skip');

    // 常用範本：一鍵填好「伸展」、上班時間每 90 分鐘、自己消失
    await page.getByRole('button', { name: '新增提醒' }).first().click();
    await page.waitForFunction(() => document.activeElement?.id === 'title');
    await page.getByRole('button', { name: '伸展', exact: true }).click();
    // 捲到下面選切換鈕：抽屜重畫後要停在原地，不能跳回最上面
    const scrolledTo = await page.evaluate(() => { const b = document.querySelector('.drawer-body'); b.scrollTop = b.scrollHeight; return b.scrollTop; });
    await page.getByRole('button', { name: '要按完成' }).click();
    await page.getByRole('button', { name: '自己消失' }).click();
    const scrollAfter = await page.evaluate(() => document.querySelector('.drawer-body').scrollTop);
    check(scrolledTo > 0 && scrollAfter === scrolledTo, `picking an option keeps the drawer where it was (${scrolledTo} → ${scrollAfter})`);
    if (shotDir) await page.screenshot({ path: path.join(shotDir, 'settings-template-light.png') });
    await page.locator('#save-btn').click();
    await page.waitForSelector('.drawer:not(.open)');
    const stretch = await page.evaluate(() => window.__mock.file.reminders.find((r) => r.title === '起來伸展一下'));
    check(stretch && stretch.repeat.kind === 'interval' && stretch.repeat.everyMinutes === 90 && stretch.time === '09:00' && stretch.repeat.until === '18:00' && stretch.style === 'notice', 'template fills an interval reminder that goes away by itself');
    // 列表上：自己消失的用訊息泡泡圖示、要按完成的用鈴鐺
    const rowIcon = (title) => page.locator('.list-row', { hasText: title }).locator('.row-dot .icon').getAttribute('style');
    check((await rowIcon('起來伸展一下')).includes('message-dots') && (await rowIcon('站起來走走')).includes('bell'), 'list shows a message bubble for go-away reminders and a bell for the rest');
    await page.waitForFunction(() => !document.getElementById('drawer').getBoundingClientRect().width || document.getElementById('drawer').getBoundingClientRect().left >= window.innerWidth);

    // 刪除先跳確認框：取消什麼都不做，確定才刪
    await page.locator('.list-row', { hasText: '站起來走走' }).click();
    await page.getByRole('button', { name: '刪除' }).click();
    await page.getByRole('alertdialog', { name: '刪除「站起來走走」？' }).waitFor();
    if (shotDir) {
      // 確認框本身、紅色按鈕滑鼠移上去、按下去：三種樣子都要看過。
      const dialog = page.getByRole('alertdialog');
      const danger = dialog.getByRole('button', { name: '刪除' });
      await page.screenshot({ path: path.join(shotDir, 'settings-confirm-light.png') });
      await danger.hover();
      await dialog.screenshot({ path: path.join(shotDir, 'confirm-hover.png') });
      await page.mouse.down();
      await dialog.screenshot({ path: path.join(shotDir, 'confirm-pressed.png') });
      // 在框裡別的地方放開：不算按到，框還開著，接著照常用 Esc 取消。
      await dialog.getByRole('heading').hover();
      await page.mouse.up();
    }
    await page.keyboard.press('Escape');
    check(await page.getByRole('alertdialog').count() === 0 && await page.evaluate(() => window.__mock.file.reminders.length) === 4, 'delete asks first and Esc cancels');
    await page.getByRole('button', { name: '刪除' }).click();
    await page.getByRole('alertdialog').getByRole('button', { name: '刪除' }).click();
    await page.waitForSelector('.drawer:not(.open)');
    check(await page.evaluate(() => window.__mock.file.reminders.length) === 3, 'confirming the dialog deletes');

    // 分頁：一進來是「提醒」；假日、紀念日各在自己的分頁；右上角的新增按鈕跟著分頁換
    const selectedTab = () => page.locator('[role=tab][aria-selected=true]').getAttribute('id');
    check(await selectedTab() === 'tab-reminders' && !(await page.getByText('國定假日與補班').isVisible()) && await page.getByRole('heading', { name: '休息提醒' }).isVisible(), 'reminders tab comes first, holidays are not on it');
    await page.locator('#tab-days').click();
    check(await page.getByText('國定假日與補班').isVisible() && await page.getByRole('button', { name: /^新增/ }).count() === 0, 'holidays tab has no add button at the top');
    if (shotDir) await page.screenshot({ path: path.join(shotDir, 'settings-days-tab-light.png') });

    // 額外上班／放假日
    await page.locator('input[type=date][aria-label="日期"]').fill('2027-07-29');
    await page.getByRole('button', { name: '加入' }).click();
    check(await page.evaluate(() => window.__mock.file.dayOverrides['2027-07-29']) === 'holiday', 'extra day saved as a day off');
    check((await page.locator('.section', { hasText: '額外上班／放假日' }).innerText()).includes('放假'), 'extra day listed as 放假');

    // 國定假日與補班：一天一個開關，關掉 = 照平常；全部關閉／全部開啟；關掉的不會跑到上面「額外上班／放假日」
    const overrides = () => page.evaluate(() => window.__mock.file.dayOverrides);
    const daySwitch = (name) => page.getByRole('checkbox', { name });
    check(await page.locator('.list-year').allInnerTexts().then((t) => t.join()) === '2026 年,2027 年', 'official days are grouped by year');
    await daySwitch('12/25（五） 行憲紀念日').click({ force: true });
    await daySwitch('2/20（六） 補行上班').click({ force: true });
    const o = await overrides();
    check(o['2026-12-25'] === 'workday' && o['2027-02-20'] === 'holiday', 'turning a holiday off makes it a workday, a make-up day a day off');
    check(await page.locator('.day-row.off .tag-off').allInnerTexts().then((t) => t.join()) === '照常上班,照常放假', 'a day turned off says what happens instead');
    check(!(await page.locator('.section', { hasText: '額外上班／放假日' }).innerText()).includes('12/25'), 'days turned off stay out of the extra days list');
    if (shotDir) await page.locator('.section', { hasText: '國定假日與補班' }).screenshot({ path: path.join(shotDir, 'official-days-some-off-light.png') });
    await page.getByRole('button', { name: '全部關閉' }).click();
    check(Object.keys(await overrides()).length === 5 && await page.getByRole('button', { name: '全部關閉' }).isDisabled(), 'turn all off');
    if (shotDir) await page.locator('.section', { hasText: '國定假日與補班' }).screenshot({ path: path.join(shotDir, 'official-days-all-off-light.png') });
    await page.getByRole('button', { name: '全部開啟' }).click();
    check(JSON.stringify(Object.keys(await overrides())) === '["2027-07-29"]' && await page.getByRole('button', { name: '全部開啟' }).isDisabled(), 'turn all back on keeps only the own special day');

    // 左右鍵換分頁：從「紀念日」按右鍵到「假日」、再按左鍵回來
    await page.locator('#tab-anniversaries').click();
    await page.keyboard.press('ArrowRight');
    const afterRight = [await selectedTab(), await page.evaluate(() => document.activeElement?.id)];
    check(afterRight.join() === 'tab-days,tab-days', `arrow keys move between tabs and keep focus on the tab (${afterRight})`);
    await page.keyboard.press('ArrowLeft');
    check(await selectedTab() === 'tab-anniversaries' && await page.getByRole('button', { name: '新增紀念日' }).count() === 1 && await page.getByRole('button', { name: '新增提醒' }).count() === 0, 'anniversaries tab puts 新增紀念日 at the top');

    // 已經開著時，又從右鍵選單「新增提醒…」叫過來：切回「提醒」分頁、打開新增的框
    await page.evaluate(() => window.__mock.emit('open-page', 'add-reminder'));
    await page.waitForFunction(() => document.activeElement?.id === 'title');
    check(await selectedTab() === 'tab-reminders' && await page.getByRole('heading', { name: '新增提醒' }).isVisible(), 'add-reminder from the pet menu opens the new reminder editor on the 提醒 tab');
    await page.keyboard.press('Escape');
    await page.locator('#tab-anniversaries').click();

    // 紀念日：列表看得到農曆日期、滿幾年、什麼時候提醒、還有幾天
    const momRow = page.locator('.list-row', { hasText: '媽媽生日' });
    const momText = await momRow.innerText();
    check(['農曆三月初五', '滿 61 年', '3 天前、當天 09:00', '12', '天後'].every((s) => momText.includes(s)), `anniversary row shows its lunar date, years, alerts and countdown (${momText.replace(/\n/g, ' ')})`);
    if (shotDir) await page.screenshot({ path: path.join(shotDir, 'settings-anniversaries-tab-light.png') });
    // 新增：國曆 2/29、2015 年、三個提醒裡刪掉一個、各自的時間
    await page.getByRole('button', { name: '新增紀念日' }).click();
    await page.waitForFunction(() => document.activeElement?.id === 'anniv-title');
    check(await page.locator('#anniv-save').isDisabled(), 'anniversary save disabled until named');
    await page.locator('#anniv-title').fill('結婚紀念日');
    await page.getByRole('button', { name: '農曆' }).click();
    check(await page.getByRole('combobox', { name: '月' }).locator('option').first().innerText() === '正月' && await page.getByRole('checkbox', { name: '閏月' }).isVisible(), 'lunar dates pick from 正月 and can be a leap month');
    await page.getByRole('button', { name: '國曆' }).click();
    await page.getByRole('combobox', { name: '月' }).selectOption('2');
    check(await page.getByRole('combobox', { name: '日' }).locator('option').count() === 29, 'February offers up to the 29th');
    await page.getByRole('combobox', { name: '日' }).selectOption('29');
    const yearField = page.locator('.field', { has: page.locator('#anniv-year') });
    if (shotDir) {
      // 年份欄位的每種樣子（淺色、深色）：空的、滑鼠移上去（出現上下箭頭）、打字中。
      for (const scheme of ['light', 'dark']) {
        await page.emulateMedia({ colorScheme: scheme });
        await yearField.screenshot({ path: path.join(shotDir, `year-empty-${scheme}.png`) });
        await page.locator('#anniv-year').hover();
        await yearField.screenshot({ path: path.join(shotDir, `year-hover-${scheme}.png`) });
        await page.locator('#anniv-year').fill('2015');
        await yearField.screenshot({ path: path.join(shotDir, `year-typing-${scheme}.png`) });
        await page.locator('#anniv-year').fill('');
      }
      await page.emulateMedia({ colorScheme: 'light' });
    }
    await page.locator('#anniv-year').fill('2015');
    await page.locator('#anniv-year').blur();
    await page.getByRole('combobox', { name: '第 1 個提醒提前幾天' }).selectOption('7');
    await page.getByRole('button', { name: '再加一個提醒' }).click();
    await page.getByLabel('第 3 個提醒幾點').fill('20:00');
    await page.getByRole('button', { name: '刪掉第 2 個提醒' }).click();
    const previewed = await page.waitForFunction(() => document.getElementById('anniv-preview')?.innerText.includes('滿 12 年'), null, { timeout: 3000 }).then(() => true, () => false);
    check(previewed && await page.locator('#anniv-preview .preview-row').count() === 3, 'editor previews the next times with years');
    if (shotDir) {
      await page.screenshot({ path: path.join(shotDir, 'anniversary-edit-light.png') });
      await page.evaluate(() => { const b = document.querySelector('.drawer-body'); b.scrollTop = b.scrollHeight; });
      await page.locator('.drawer').screenshot({ path: path.join(shotDir, 'anniversary-edit-bottom-light.png') });
    }
    await page.locator('#anniv-save').click();
    await page.waitForSelector('.drawer:not(.open)');
    const wedding = await page.evaluate(() => window.__mock.file.anniversaries.find((a) => a.title === '結婚紀念日'));
    check(JSON.stringify([wedding?.date, wedding?.year, wedding?.alerts]) === JSON.stringify([{ calendar: 'solar', month: 2, day: 29 }, 2015, [{ daysBefore: 7, time: '09:00' }, { daysBefore: 1, time: '20:00' }]]), `anniversary saved with its date, year and alerts (${JSON.stringify(wedding)})`);
    // 刪除要先確認
    await page.waitForFunction(() => document.getElementById('drawer').getBoundingClientRect().left >= window.innerWidth);
    await page.locator('.list-row', { hasText: '結婚紀念日' }).click();
    await page.locator('.drawer').getByRole('button', { name: '刪除' }).click();
    await page.getByRole('alertdialog').getByRole('button', { name: '刪除' }).click();
    await page.waitForSelector('.drawer:not(.open)');
    check(await page.evaluate(() => window.__mock.file.anniversaries.map((a) => a.title).join()) === '媽媽生日', 'anniversary deleted after confirming');
    await page.waitForFunction(() => document.getElementById('drawer').getBoundingClientRect().left >= window.innerWidth);
    // 紀念日的框跟提醒共用一般頁的設定：底下那行一樣帶過去
    await page.getByRole('button', { name: '去設定' }).click();
    await page.waitForFunction(() => state.page === 'general');
    check(await page.locator('section[data-sub="跳出來的框"]').isVisible(), '去設定 under anniversaries opens the shared box settings');

    // 桌寵：換一隻寫進設定
    await page.locator('.nav-item[data-page="pets"]').click();
    await page.locator('.pet-card', { hasText: '水豚（側面）' }).click();
    check(await page.evaluate(() => window.__mock.config.pet) === 'capybara-side', 'switching pet writes config');
    // 動作圖還沒下載的桌寵：點了先下載，失敗就留在原本那隻，成功才換過去
    const dolphin = page.locator('.pet-card', { hasText: '海豚' });
    check((await dolphin.innerText()).includes('下載'), 'a pet not downloaded yet says so');
    await dolphin.click();
    await page.waitForFunction(() => window.__mock.finishDownload);
    check(await dolphin.getAttribute('aria-busy') === 'true' && (await dolphin.innerText()).includes('下載中'), 'the card shows it is downloading');
    if (shotDir) await page.locator('.pet-grid').screenshot({ path: path.join(shotDir, 'pets-downloading-light.png') });
    await page.evaluate(() => window.__mock.finishDownload(false));
    await page.waitForFunction(() => document.getElementById('toast').textContent.includes('下載失敗'));
    check(await page.evaluate(() => window.__mock.config.pet) === 'capybara-side' && await dolphin.getAttribute('aria-busy') === 'false', 'a failed download keeps the current pet');
    await dolphin.click();
    await page.waitForFunction(() => window.__mock.finishDownload);
    await page.evaluate(() => window.__mock.finishDownload(true));
    await page.waitForFunction(() => window.__mock.config.pet === 'dolphin');
    check(!(await dolphin.innerText()).includes('下載'), 'a downloaded pet is switched to and loses the download badge');
    // 刪掉下載的圖：一樣先確認；刪的是正在用的那隻就換回預設那隻，卡片變回「下載」
    const removeDolphin = page.locator('.pet-cell', { hasText: '海豚' }).getByRole('button', { name: '刪除' });
    await removeDolphin.click();
    await page.getByRole('alertdialog').getByRole('button', { name: '取消' }).click();
    check(await page.evaluate(() => !window.__mock.calls.some((c) => c.cmd === 'remove_pet_download')), 'removing a download asks first');
    if (shotDir) await page.locator('.pet-grid').screenshot({ path: path.join(shotDir, 'pets-removable-light.png') });
    await removeDolphin.click();
    await page.getByRole('alertdialog').getByRole('button', { name: '刪除' }).click();
    await page.waitForFunction(() => window.__mock.calls.some((c) => c.cmd === 'remove_pet_download'));
    await page.locator('.pet-card', { hasText: '海豚' }).getByText('下載').waitFor();
    check(await page.evaluate(() => window.__mock.config.pet) === 'capybara', 'removing the current pet switches back to the default one');
    check(await page.locator('.pet-cell', { hasText: '海豚' }).getByRole('button', { name: '刪除' }).count() === 0, 'a removed pet can be downloaded again, not removed');
    await page.locator('.pet-card', { hasText: '水豚（側面）' }).click();
    check((await page.locator('.pet-card', { hasText: '水豚' }).first().innerText()).includes('陪你 12 天'), 'pet card shows days together');
    // 取名字：寫進設定，卡片與側欄跟著換；清空就回到桌寵包自己的名字
    const nameBox = () => page.getByRole('textbox', { name: '名字' });
    check(await nameBox().getAttribute('placeholder') === '水豚（側面）' && await nameBox().inputValue() === '', 'name box shows the pet kind until named');
    await nameBox().fill('  圓圓 ');
    await nameBox().press('Enter');
    await page.locator('.pet-card', { hasText: '圓圓' }).waitFor();
    check(await page.evaluate(() => window.__mock.config.petNames?.['capybara-side']) === '圓圓' && await page.locator('#brand-name').innerText() === '圓圓', 'naming the pet writes config and shows the name');
    if (shotDir) await page.locator('.section', { hasText: '活潑程度' }).screenshot({ path: path.join(shotDir, `settings-pet-name-${scheme}.png`) });
    if (shotDir) await page.locator('.pet-grid').screenshot({ path: path.join(shotDir, `pets-grid-${scheme}.png`) });
    await nameBox().fill('');
    await nameBox().press('Enter');
    await page.locator('.pet-card', { hasText: '水豚（側面）' }).waitFor();
    check(await page.evaluate(() => !('capybara-side' in (window.__mock.config.petNames || {}))), 'clearing the name goes back to the pet kind');
    const userBox = page.getByRole('textbox', { name: '怎麼叫你' });
    await userBox.fill(' 小明 ');
    await userBox.press('Enter');
    await page.waitForFunction(() => window.__mock.config.userName === '小明');
    check(await userBox.inputValue() === '小明', 'what the pet calls you is saved trimmed');
    await page.getByRole('button', { name: '大' }).click();
    check(await page.evaluate(() => window.__mock.config.sizeDip) === 176, 'size choice writes config');
    await page.getByRole('button', { name: '安靜' }).click();
    await page.getByRole('button', { name: '常講' }).click();
    await page.getByRole('button', { name: '避開這些地方' }).click();
    await page.getByRole('checkbox', { name: '站到視窗上' }).click({ force: true });
    await page.getByRole('button', { name: '10 分' }).click();
    const cfg = await page.evaluate(() => window.__mock.config);
    check(cfg.activity === 'calm' && cfg.roam === 'avoid' && cfg.talk === 'often' && cfg.standOnWindows === false && cfg.sleepAfterSecs === 600, 'behavior settings write config');
    // 避開這些地方：列出畫好的框、可以刪、按新增請核心在螢幕上畫
    check(await page.getByText('600 × 140').isVisible(), 'forbidden areas are listed with their size');
    await page.getByRole('button', { name: '新增禁止範圍' }).click();
    check(await page.evaluate(() => window.__mock.calls.some((c) => c.cmd === 'drawArea' && c.kind === 'forbidden')), 'adding a forbidden area asks the core to draw one');
    await page.locator('.setting', { hasText: '禁止範圍 2' }).waitFor({ timeout: 2000 }).catch(() => {});
    check(await page.getByText('300 × 200').isVisible(), 'an area the core just drew shows up without reopening settings');
    // 滑鼠移到那一列：請核心在桌面上框出來；移開就收掉
    await page.locator('.setting', { hasText: '禁止範圍 1' }).hover();
    if (shotDir) await page.locator('.setting', { hasText: '禁止範圍 1' }).screenshot({ path: path.join(shotDir, 'settings-area-hover-light.png') });
    check(await page.evaluate(() => window.__mock.calls.some((c) => c.cmd === 'previewArea' && c.kind === 'forbidden' && c.area?.left === 100 && c.area?.bottom === 1040 && c.blink)), 'hovering a forbidden area previews it blinking on the desktop');
    check(await page.locator('.setting', { hasText: '禁止範圍 1' }).evaluate((el) => getComputedStyle(el).cursor) === 'pointer', 'an area row shows a pointing hand');
    const before = await page.evaluate(() => window.__mock.calls.length);
    await page.locator('.setting', { hasText: '禁止範圍 1' }).locator('.setting-title').click();
    check(await page.evaluate((n) => window.__mock.calls.slice(n).some((c) => c.cmd === 'previewArea' && c.blink), before), 'clicking an area row blinks it again');
    await page.getByRole('heading', { name: '活動' }).hover();
    check(await page.evaluate(() => { const c = window.__mock.calls.at(-1); return c.cmd === 'previewArea' && !c.area; }), 'leaving the row hides the preview');
    await page.getByRole('button', { name: '刪除禁止範圍 1' }).click();
    check(await page.evaluate(() => window.__mock.config.forbiddenAreas.length) === 1, 'deleting a forbidden area writes config');
    await page.getByRole('button', { name: '只在範圍內' }).click();
    await page.getByRole('button', { name: '畫範圍' }).click();
    check(await page.evaluate(() => window.__mock.calls.some((c) => c.cmd === 'drawArea' && c.kind === 'allowed')), 'drawing the allowed area asks the core');
    if (shotDir) await page.screenshot({ path: path.join(shotDir, 'settings-pets-light.png') });

    // 新增桌寵：選一張圖 → 看到整理好的樣子 → 取名字 → 完成就換過去
    const tinyPng = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+ip1sAAAAASUVORK5CYII=', 'base64');
    await page.getByRole('button', { name: '新增桌寵' }).click();
    check(await page.locator('#create-pet').isDisabled(), 'new pet: done disabled before picking an image');
    await page.locator('.drawer input[type=file]').setInputFiles({ name: 'cat.png', mimeType: 'image/png', buffer: tinyPng });
    await page.waitForSelector('img[alt="整理好的桌寵"]');
    if (shotDir) await page.screenshot({ path: path.join(shotDir, 'settings-newpet-light.png') });
    check(await page.locator('.piece-strip img').count() === 4, 'a four-pose sheet shows its four pieces before creating');
    await page.locator('#pet-name').fill('小白');
    await page.locator('#create-pet').click();
    await page.waitForSelector('#action-walk');
    check(await page.evaluate(() => window.__mock.config.pet) === 'my-1' && (await page.locator('#brand-name').innerText()) === '小白', 'new pet created from one image becomes the current pet and opens its action editor');

    // 動作編輯：一次加好幾張 → 出現速度；調快、看提示詞、刪一張、多一組待機
    const walk = page.locator('#action-walk');
    await walk.locator('.thumb.add input[type=file]').setInputFiles([{ name: 'w1.png', mimeType: 'image/png', buffer: tinyPng }, { name: 'w2.png', mimeType: 'image/png', buffer: tinyPng }]);
    await walk.locator('.thumb:not(.add)').nth(1).waitFor();
    check(await page.evaluate(() => window.__mock.calls.some((c) => c.cmd === 'add_frames' && c.state === 'walk' && c.count === 2)), 'several images can be added to an action at once');
    check(await page.evaluate(() => window.__mock.calls.some((c) => c.cmd === 'switchPet' && c.id === 'my-1')), 'changing frames reloads the current pet');
    await walk.getByRole('button', { name: '快' }).click();
    check(await page.evaluate(() => window.__mock.calls.some((c) => c.cmd === 'set_action_speed' && c.state === 'walk' && c.fps === 12)), 'speed buttons write a faster fps');
    await walk.getByRole('button', { name: '給 AI 的提示詞' }).click();
    check((await walk.locator('.prompt-text').innerText()).includes('走路'), 'prompt for the action is shown');
    await walk.getByRole('button', { name: '下載範例圖' }).click();
    check(await page.evaluate(() => window.__mock.calls.some((c) => c.cmd === 'save_example' && c.state === 'walk')), 'example image can be saved');
    if (shotDir) await page.screenshot({ path: path.join(shotDir, 'settings-actions-light.png'), fullPage: true });
    await walk.locator('.thumb:not(.add)').first().hover();
    await walk.getByRole('button', { name: '刪掉第 1 張' }).click();
    await page.waitForFunction(() => document.querySelectorAll('#action-walk .thumb:not(.add)').length === 1);
    check(true, 'a frame can be removed');
    await page.locator('#action-idle .add-group input[type=file]').setInputFiles({ name: 'idle2.png', mimeType: 'image/png', buffer: tinyPng });
    await page.waitForFunction(() => document.querySelectorAll('#action-idle .action-group').length === 2);
    check(await page.evaluate(() => window.__mock.calls.some((c) => c.cmd === 'add_frames' && c.state === 'idle' && c.variant === '2')), 'another idle group can be added');

    await page.getByRole('button', { name: '刪除這隻' }).click();
    check(await page.evaluate(() => window.__mock.pets.length) === 4 && await page.getByRole('alertdialog').getByText('救不回來').isVisible(), 'deleting a pet asks first');
    await page.getByRole('alertdialog').getByRole('button', { name: '刪除' }).click();
    await page.waitForSelector('.pet-grid');
    check(await page.evaluate(() => window.__mock.pets.length === 3 && window.__mock.config.pet !== 'my-1'), 'deleting the current custom pet switches to another one');
    check(await page.locator('.pet-cell', { hasText: '水豚（側面）' }).getByRole('button', { name: '編輯動作' }).count() === 0, 'built-in pets have no edit button');

    // 視窗歸位：送指令給核心
    await page.locator('.nav-item[data-page="windows"]').click();
    await page.getByRole('button', { name: '記住目前位置' }).click();
    check(await page.evaluate(() => window.__mock.calls.some((c) => c.cmd === 'saveLayout')), 'save layout sends command');
    await page.getByRole('checkbox', { name: '記住新視窗時說一聲' }).click({ force: true });
    check(await page.evaluate(() => window.__mock.config.announceNewWindows) === false, 'new-window announcement switch writes config');
    await page.getByRole('checkbox', { name: '自動搬回時跳通知' }).click({ force: true });
    check(await page.evaluate(() => window.__mock.config.announceRestore) === false, 'auto-restore notice switch writes config');
    if (shotDir) await page.screenshot({ path: path.join(shotDir, 'settings-windows-light.png') });

    // 專注：開始專注送指令給核心；時間、倒數方式寫進設定
    await page.locator('.nav-item[data-page="focus"]').click();
    await page.getByRole('button', { name: '開始專注' }).click();
    check(await page.evaluate(() => window.__mock.calls.some((c) => c.cmd === 'focusStart')), 'start focus sends command');
    // 專注中：按鈕跟右鍵選單一樣變成「停止專注（還剩幾分）」
    await page.getByRole('button', { name: '停止專注（還剩 25 分）' }).click();
    check(await page.evaluate(() => window.__mock.calls.some((c) => c.cmd === 'focusStop')), 'stop focus sends command');
    await page.getByRole('button', { name: '開始專注' }).waitFor();
    await page.getByRole('button', { name: '45 分' }).click();
    await page.getByRole('button', { name: '滑鼠移過去才顯示' }).click();
    check(await page.evaluate(() => { const c = window.__mock.config; return c.focusMinutes === 45 && c.focusCountdown === 'hover'; }), 'focus length and countdown mode write config');
    if (shotDir) await page.screenshot({ path: path.join(shotDir, 'settings-focus-light.png') });

    // 天氣：預設關；打開後選地點、講天氣的時間、資料來源
    await page.locator('.nav-item[data-page="weather"]').click();
    await page.getByRole('checkbox', { name: '天氣', exact: true }).click({ force: true });
    check(await page.evaluate(() => window.__mock.config.features.weather) === true, 'weather switch turns the feature on');
    check(await page.getByText('先選地點，才看得到天氣').isVisible() && await page.getByRole('button', { name: '目前位置' }).isVisible()
      && !(await page.getByRole('button', { name: '看看樣子' }).count()) && !(await page.getByLabel('講今天的天氣的時間').count()), 'no place yet: only the pick-a-place step shows');
    await page.getByLabel('縣市').selectOption('臺中市');
    check(await page.evaluate(() => window.__mock.config.weatherTown) === '66000060', 'picking a county picks its first town');
    await page.getByLabel('縣市').selectOption('臺北市');
    await page.getByLabel('鄉鎮市區').selectOption('63000020');
    check(await page.evaluate(() => window.__mock.config.weatherTown) === '63000020', 'picking a town writes config');
    await page.getByRole('button', { name: '目前位置' }).click();
    await page.waitForFunction(() => window.__mock.config.weatherTown === '66000060');
    check(await page.getByLabel('鄉鎮市區').inputValue() === '66000060', 'current location picks the nearest town');
    const forecast = page.locator('.forecast');
    check(await forecast.locator('.fc-times').getByText('現在').isVisible() && await forecast.locator('.fc-col').count() === 10, 'picking a place shows the rest of today hour by hour');
    await forecast.getByRole('button', { name: '明天' }).click();
    check(await forecast.locator('.fc-col').count() === 24 && await forecast.locator('.fc-rainbars text').count() === 7, 'tomorrow tab shows tomorrow, labelling every hour that may rain');
    // 視窗最窄（tauri.conf.json 的 minWidth）時，明天 24 格的降雨數字也不能疊在一起。
    const rainLabelsApart = () => forecast.locator('.fc-rainbars text').evaluateAll((els) => els
      .map((el) => el.getBoundingClientRect()).every((r, i, all) => i === 0 || all[i - 1].right <= r.left));
    check(await rainLabelsApart(), 'rain labels do not overlap');
    await page.setViewportSize({ width: 800, height: 700 });
    check(await rainLabelsApart(), 'rain labels do not overlap in the narrowest window');
    await page.setViewportSize({ width: 1000, height: 700 });
    await forecast.locator('.fc-col').nth(14).hover();
    check(await forecast.getByText('14 點　有雨　23°　降雨 70%').isVisible(), 'hovering an hour shows all of its numbers');
    await page.evaluate(() => openPage('weather'));
    check(await page.locator('.forecast .fc-col').count() === 10, 'opening the weather page from a today card lands on today');
    await page.evaluate(() => openPage('weather-tomorrow'));
    check(await page.locator('.forecast .fc-col').count() === 24, 'opening it from a tomorrow card lands on tomorrow');
    await page.evaluate(() => openPage('weather'));
    await page.evaluate(() => { window.__mock.locateError = 'denied'; });
    await page.getByRole('button', { name: '目前位置' }).click();
    await page.getByRole('button', { name: '打開定位設定' }).click();
    check(await page.evaluate(() => window.__mock.calls.some((c) => c.cmd === 'open_location_settings')), 'location turned off says how to turn it on');
    await page.evaluate(() => { window.__mock.locateError = null; });
    await page.getByLabel('縣市').selectOption('臺北市');
    await page.getByLabel('鄉鎮市區').selectOption('63000020');
    // 一格一格打：打到一半（「1」）不能存，也不能重畫把打到一半的格子換掉，不然「17」會變「07」。
    await page.getByLabel('講明天的天氣的時間').focus();
    await page.keyboard.type('1730');
    await page.getByLabel('講明天的天氣的時間').blur();
    check(await page.evaluate(() => window.__mock.config.weatherTomorrowAt) === '17:30', 'typing the weather time digit by digit keeps every digit');
    await page.getByRole('checkbox', { name: '講明天的天氣' }).click({ force: true });
    check(await page.evaluate(() => window.__mock.config.weatherTomorrow) === false && await page.getByLabel('講明天的天氣的時間').isDisabled(), 'switching tomorrow off disables its time');
    await page.getByRole('button', { name: '中央氣象署' }).click();
    check(await page.evaluate(() => window.__mock.config.weatherSource) === 'cwa', 'picking a source writes config');
    await page.getByLabel('授權碼').fill('bad');
    await page.getByRole('button', { name: '儲存' }).click();
    await page.getByText('授權碼不對，再複製一次看看').waitFor();
    check(await page.evaluate(() => window.__mock.cwaKey) === null, 'a wrong key is not saved and says so');
    await page.getByLabel('授權碼').fill('CWA-1234-ABCD');
    await page.getByRole('button', { name: '儲存' }).click();
    await page.getByText('••••ABCD').waitFor();
    check(!(await page.getByLabel('授權碼').isVisible()), 'a saved key shows only its last four characters');
    await page.getByRole('button', { name: '看看樣子' }).click();
    check(await page.evaluate(() => window.__mock.calls.some((c) => c.cmd === 'weather' && c.day === 'today')), 'weather preview asks the pet for today');
    if (shotDir) await page.screenshot({ path: path.join(shotDir, 'settings-weather-light.png') });

    // 傳話紀錄：照來源分組、打開就算看過、還沒按完成的確認框可以從這裡按完成、清除送指令給核心
    await page.locator('.nav-item[data-page="relay"]').click();
    await page.locator('.relay-group h3', { hasText: 'Claude' }).waitFor();
    check(JSON.stringify(await page.locator('.relay-group h3').allInnerTexts()) === JSON.stringify(['Claude', '沒有署名']), 'relay log groups by sender, latest sender first');
    check(await page.evaluate(() => window.__mock.calls.some((c) => c.cmd === 'relayLogSeen')), 'opening the relay log marks it seen');
    check(await page.locator('.page-hint code').innerText() === 'Youban.exe --relay-help', 'relay page points to the full usage');
    await page.getByRole('button', { name: '3 天' }).click();
    await page.getByRole('button', { name: '50 則' }).click();
    check(await page.evaluate(() => window.__mock.config.relayKeepDays === 3 && window.__mock.config.relayMaxEntries === 50), 'relay log retention writes config');
    await page.evaluate(() => { navigator.clipboard.writeText = async (t) => { window.__copied = t; }; });
    await page.getByRole('button', { name: '複製給 AI 的說明' }).click();
    check(await page.evaluate(() => window.__copied?.includes('"C:\\Pets\\Youban.exe" --relay-help') && window.__copied.includes('CLAUDE CODE HOOKS')), 'copy for AI gives the real path and points to the hook guide');
    check(await page.locator('.list-row', { hasText: '建置完成' }).getByRole('button', { name: '完成' }).count() === 0, 'notices have no done button');
    await page.locator('.list-row', { hasText: 'PR 等你審' }).locator('.row-meta').getByText('有 2 則新留言').dblclick();
    check((await page.evaluate(() => window.getSelection().toString())).length > 0, 'relay log text can be selected to copy');
    check(await page.locator('.list-row', { hasText: '部署到測試站失敗' }).locator('.row-title').evaluate((el) => el.scrollWidth <= el.clientWidth && el.getClientRects().length > 0 && el.offsetHeight > parseFloat(getComputedStyle(el).lineHeight) * 1.5), 'long relay titles wrap instead of being cut off');
    await page.evaluate(() => window.getSelection().removeAllRanges());
    if (shotDir) await page.screenshot({ path: path.join(shotDir, 'settings-relay-light.png') });
    await page.locator('.list-row', { hasText: 'PR 等你審' }).getByRole('button', { name: '完成' }).click();
    check(await page.evaluate(() => window.__mock.calls.some((c) => c.cmd === 'relayDone' && c.key === '#2')), 'done in the relay log is sent to the core');
    await page.locator('.list-row', { hasText: 'PR 等你審' }).getByRole('button', { name: '完成' }).waitFor({ state: 'detached' });
    await page.locator('.relay-group', { hasText: '沒有署名' }).getByRole('button', { name: '清除' }).click();
    check(await page.evaluate(() => window.__mock.calls.some((c) => c.cmd === 'relayLogClear' && 'from' in c && c.from === null)), 'clearing one sender sends that sender');
    await page.locator('.relay-group h3', { hasText: '沒有署名' }).waitFor({ state: 'detached' });
    check(await page.getByRole('button', { name: '全部清除' }).count() === 0, 'clear all is hidden with only one sender');
    // 又有第二個來源傳話進來，「全部清除」才出現
    await page.evaluate(() => window.__mock.relayLog.entries.push({ key: '#5', title: '測試跑完了', detail: null, from: 'Codex', at: '2026-11-24T09:10:00', style: 'notice', done: false }));
    await page.locator('.nav-item[data-page="windows"]').click();
    await page.locator('.nav-item[data-page="relay"]').click();
    await page.locator('.relay-group h3', { hasText: 'Codex' }).waitFor();
    await page.getByRole('button', { name: '全部清除' }).click();
    await page.locator('.empty-title', { hasText: '還沒有人傳話給你' }).waitFor();
    check(await page.evaluate(() => window.__mock.calls.some((c) => c.cmd === 'relayLogClear' && !('from' in c))), 'clear all sends no sender');
    await page.locator('.nav-item[data-page="windows"]').click();

    // 點一個視窗直接打數字改位置；寬高空著不能套用
    await page.locator('.list-row', { hasText: '記事本' }).click();
    await page.locator('#win-left:focus').waitFor();
    await page.locator('#win-height').fill('');
    check(await page.getByRole('button', { name: '套用' }).isDisabled(), 'empty window size cannot be applied');
    await page.locator('#win-height').fill('720');
    await page.locator('#win-left').fill('-8');
    if (shotDir) await page.screenshot({ path: path.join(shotDir, 'settings-window-edit-light.png') });
    await page.getByRole('button', { name: '套用' }).click();
    check(await page.evaluate(() => window.__mock.calls.some((c) => c.cmd === 'editWindow' && c.id === 4242 && c.left === -8 && c.top === 50 && c.width === 800 && c.height === 720)), 'editing a window sends its new position');
    // 抽屜滑出去之前還蓋在右半邊，下面的 force click 會點到它。
    await page.waitForFunction(() => document.getElementById('drawer').getBoundingClientRect().left >= window.innerWidth);

    // 工作區：分頁排在它的視窗底下；Claude 寫追到的最後那場、命令列寫最後的資料夾；拿得到圖示的用程式自己的
    const drawerGone = () => page.waitForFunction(() => document.getElementById('drawer').getBoundingClientRect().left >= window.innerWidth);
    await page.locator('.nav-item[data-page="workspaces"]').click();
    const work = page.locator('.section', { hasText: '上班' });
    // 用標題找那一列（命令列的資料夾裡也有 my-app）
    const wsRow = (title) => work.locator('.list-row').filter({ has: page.locator('.row-title', { hasText: new RegExp(`^${title}$`) }) });
    await work.locator('.list-row img').first().waitFor();
    const wsRows = await work.locator('.list-row.clickable').allInnerTexts();
    check(wsRows.length === 3 && wsRows[0].includes('記事本') && wsRows[0].includes('縮小') && wsRows[1].includes('修登入') && wsRows[1].includes('最大化') && wsRows[2].includes('分頁') && wsRows[2].includes('D:\\Repos\\my-app\\src'), `workspace items list tabs under their window with the last session and folder (${wsRows.join(' | ')})`);
    check(await wsRow('記事本').locator('img').count() === 1 && await wsRow('my-app').locator('img').count() === 0, 'an item shows its program icon when there is one');
    if (shotDir) await page.screenshot({ path: path.join(shotDir, 'settings-workspaces-light.png') });
    // 全部開啟；勾了幾項就只開那幾項
    await work.getByRole('button', { name: '全部開啟' }).click();
    check(await page.evaluate(() => window.__mock.calls.some((c) => c.cmd === 'openWorkspace' && c.id === 'work' && !c.items)), 'open all sends the whole workspace');
    await page.getByRole('checkbox', { name: '選 記事本' }).check();
    await work.getByRole('button', { name: '開啟 1 項' }).click();
    check(await page.evaluate(() => window.__mock.calls.some((c) => c.cmd === 'openWorkspace' && c.items?.join() === 'np')), 'opening checked items sends only those');
    // 存下目前的視窗：一按就打開抽屜說正在看，掃完之前會掃視窗的按鈕都不能按；清單不等圖示
    const saveCurrent = page.getByRole('button', { name: '存下目前的視窗' });
    await page.evaluate(() => { window.__mock.hold('capture'); window.__mock.hold('icons'); });
    await saveCurrent.click();
    await page.waitForSelector('.drawer.open');
    check(await page.locator('.drawer').getByText('正在看有哪些視窗…').isVisible() && await saveCurrent.isDisabled() && await work.getByRole('button', { name: '加入目前的視窗' }).isDisabled(), 'the drawer opens at once while windows are scanned, and a second scan cannot start');
    await page.evaluate(() => window.__mock.release('capture'));
    await page.locator('.drawer').getByRole('checkbox', { name: '選 小算盤' }).waitFor();
    check(await page.locator('.drawer .list-row img').count() === 0 && !(await saveCurrent.isDisabled()), 'scanned windows are listed before their icons arrive');
    await page.evaluate(() => window.__mock.release('icons'));
    await page.locator('.drawer .list-row img').first().waitFor();
    await page.locator('.drawer').getByRole('button', { name: '取消' }).click();
    await drawerGone();
    // 核心一直沒掃完：抽屜收起來、說怎麼辦，不拿舊的清單出來
    await page.evaluate(() => { window.__mock.captureError = '柚伴一直沒看完視窗，等一下再按一次'; });
    await saveCurrent.click();
    await drawerGone();
    check(await page.evaluate(() => document.getElementById('toast').textContent.includes('等一下再按一次')) && !(await saveCurrent.isDisabled()), 'a scan that never finishes closes the drawer and says to try again');
    await page.evaluate(() => { window.__mock.captureError = null; });
    // 沒取名就叫「新增工作區」，被用掉了接「(2)」；掃到的全部先勾好，分頁跟著它的視窗
    for (const expected of ['新增工作區', '新增工作區 (2)']) {
      await page.getByRole('button', { name: '存下目前的視窗' }).click();
      await page.waitForSelector('.drawer.open');
      check(await page.locator('#ws-name').getAttribute('placeholder') === expected, `the name field shows the default name (${expected})`);
      if (shotDir && expected === '新增工作區') await page.locator('.drawer').screenshot({ path: path.join(shotDir, 'workspace-unnamed-light.png') });
      await page.locator('#capture-save').click();
      await drawerGone();
      check(await page.evaluate((n) => window.__mock.workspaces.list.some((w) => w.name === n), expected), `an unnamed workspace is saved as ${expected}`);
    }
    await page.getByRole('button', { name: '存下目前的視窗' }).click();
    await page.waitForSelector('.drawer.open');
    await page.locator('#ws-name').fill('下班');
    check((await page.locator('#capture-save').innerText()).trim() === '存下 4 項', 'the save button says how many will be saved');
    await page.locator('#capture-save').click();
    await drawerGone();
    const home = await page.evaluate(() => window.__mock.workspaces.list.find((w) => w.name === '下班')?.items.map((i) => `${i.title}:${i.tabOf ?? ''}`).join());
    check(home === '記事本:,小算盤:,my-app:,undead:c-cl', `saving current windows keeps tabs in their window (${home})`);
    // 加入目前的視窗：這套已經有的不能勾；全選只管勾得到的；新分頁加進這套裡原本那個視窗
    await work.getByRole('button', { name: '加入目前的視窗' }).click();
    await page.waitForSelector('.drawer.open');
    const captureBox = (title) => page.locator('.drawer').getByRole('checkbox', { name: `選 ${title}` });
    const captureAll = page.locator('.drawer .list-head').getByRole('checkbox');
    check(await captureBox('記事本').isDisabled() && await captureBox('my-app').isDisabled() && await captureBox('小算盤').isChecked() && await captureBox('undead').isChecked() && await captureAll.isChecked(), 'windows already in the workspace cannot be picked again');
    check((await page.locator('.drawer .list-row', { hasText: 'undead' }).getAttribute('class')).includes('ws-tab'), 'a new tab shows under its window');
    await captureAll.click();
    check(!(await captureBox('小算盤').isChecked()) && !(await captureBox('undead').isChecked()) && await page.locator('#capture-save').isDisabled(), 'select all clears everything when all were picked');
    await captureBox('undead').check();
    check(await captureAll.evaluate((e) => e.indeterminate) && (await page.locator('#capture-save').innerText()).trim() === '加入 1 項', 'picking some shows select all as partly picked');
    if (shotDir) await page.locator('.drawer').screenshot({ path: path.join(shotDir, 'workspace-capture-light.png') });
    await captureAll.click();
    check(await captureBox('小算盤').isChecked() && (await page.locator('#capture-save').innerText()).trim() === '加入 2 項', 'select all picks only the windows not in the workspace');
    await page.locator('#capture-save').click();
    await drawerGone();
    const added = await page.evaluate(() => window.__mock.workspaces.list[0].items.map((i) => `${i.id}:${i.tabOf ?? ''}`).join());
    check(added === 'np:,cl:,sh:cl,c-calc:,c-undead:cl', `a new tab of a window already in the workspace joins that window (${added})`);
    // Claude 那項：改成固定一場，從這個資料夾的對話裡挑
    await wsRow('my-app').click();
    await page.waitForSelector('.drawer.open');
    check(await page.locator('.drawer').getByText('上次：修登入').isVisible(), 'a Claude item shows which conversation it will resume');
    await page.locator('.drawer').getByRole('button', { name: '固定一場' }).click();
    await page.getByRole('combobox', { name: '固定接哪一場' }).selectOption('s-new');
    // 開好之後的樣子三選一：一般、最大化、縮小
    check(await page.locator('.drawer').getByRole('button', { name: '最大化' }).getAttribute('aria-pressed') === 'true', 'the item editor shows the saved window state');
    await page.locator('.drawer').getByRole('button', { name: '縮小' }).click();
    if (shotDir) await page.locator('.drawer').screenshot({ path: path.join(shotDir, 'workspace-item-state-light.png') });
    await page.locator('#item-save').click();
    await drawerGone();
    const claudeItem = await page.evaluate(() => window.__mock.workspaces.list[0].items.find((i) => i.id === 'cl'));
    check(claudeItem.resume === 'pinned' && claudeItem.session === 's-new', `pinning a conversation saves it (${claudeItem.resume} ${claudeItem.session})`);
    check(claudeItem.state === 'minimized' && !('maximized' in claudeItem), `choosing minimized saves the window state (${claudeItem.state})`);
    // 分頁沒有自己的位置；改成自己一個視窗才有
    await wsRow('建置').click();
    await page.waitForSelector('.drawer.open');
    const hadPlace = await page.locator('#it-left').count();
    await page.locator('#it-tab').selectOption({ label: '自己一個視窗' });
    check(hadPlace === 0 && await page.locator('#it-left').isVisible(), 'a tab has no position until it gets its own window');
    await page.locator('#item-save').click();
    await drawerGone();
    check(await page.evaluate(() => window.__mock.workspaces.list[0].items.find((i) => i.id === 'sh').tabOf) === null, 'moving a tab to its own window saves it');
    // 勾幾項一次刪：勾了才出現；要先確認，取消什麼都不動；刪掉的視窗底下的分頁變成自己一個視窗
    const workAll = work.locator('.list-head').getByRole('checkbox');
    check(!(await work.getByRole('button', { name: /^刪除/ }).count()), 'delete shows up only after picking items');
    await work.getByRole('checkbox', { name: '選 my-app' }).check();
    await work.getByRole('checkbox', { name: '選 小算盤' }).check();
    check(await workAll.evaluate((e) => e.indeterminate), 'picking some items shows select all as partly picked');
    if (shotDir) await work.screenshot({ path: path.join(shotDir, 'workspace-picked-light.png') });
    await work.getByRole('button', { name: '刪除 2 項' }).click();
    const batchDialog = page.getByRole('alertdialog', { name: '刪除 2 項？' });
    check((await batchDialog.innerText()).includes('my-app、小算盤'), 'the confirm dialog names what will be deleted');
    await page.keyboard.press('Escape');
    check(await page.evaluate(() => window.__mock.workspaces.list[0].items.length) === 5 && await work.getByRole('button', { name: '刪除 2 項' }).isVisible(), 'cancelling deletes nothing and keeps the picks');
    await work.getByRole('button', { name: '刪除 2 項' }).click();
    await page.getByRole('alertdialog').getByRole('button', { name: '刪除' }).click();
    await page.waitForFunction(() => window.__mock.workspaces.list[0].items.length === 3);
    const left = await page.evaluate(() => window.__mock.workspaces.list[0].items.map((i) => `${i.id}:${i.tabOf ?? ''}`).join());
    check(left === 'np:,sh:,c-undead:', `deleting picked items keeps the rest and frees their tabs (${left})`);
    await workAll.check();
    check(await work.getByRole('button', { name: '刪除 3 項' }).isVisible(), 'select all picks every item');
    await workAll.uncheck();
    check(!(await work.getByRole('button', { name: /^刪除/ }).count()), 'clearing select all hides delete');

    // 檔案總管的分頁跟終端機一樣：存下時跟著它的視窗；之後新開的分頁加進這套裡開著同一個資料夾的那個檔案總管
    const explorerCapture = (prefix, folders) => page.evaluate(([p, list]) => {
      const owner = `${p}-0`;
      window.__mock.captured = {
        items: list.map((folder, i) => ({ id: `${p}-${i}`, kind: 'app', title: folder.split('\\').pop(), exe: 'C:\\Windows\\explorer.exe', args: `"${folder}"`, cwd: '', tabOf: i ? owner : null, left: 0, top: 0, width: 900, height: 700, state: 'normal' })),
        same: {},
      };
    }, [prefix, folders]);
    await explorerCapture('a', ['D:\\Repos', 'D:\\Docs']);
    await work.getByRole('button', { name: '加入目前的視窗' }).click();
    await page.waitForSelector('.drawer.open');
    check((await page.locator('.drawer .list-row', { hasText: 'Docs' }).getAttribute('class')).includes('ws-tab'), 'an explorer tab shows under its window');
    await page.locator('#capture-save').click();
    await drawerGone();
    check((await wsRow('Docs').innerText()).includes('分頁'), 'a saved explorer tab is listed as a tab of its window');
    await explorerCapture('b', ['D:\\Repos', 'D:\\Docs', 'D:\\Pictures']);
    await work.getByRole('button', { name: '加入目前的視窗' }).click();
    await page.waitForSelector('.drawer.open');
    check(await captureBox('Repos').isDisabled() && await captureBox('Docs').isDisabled() && await captureBox('Pictures').isChecked(), 'explorer tabs already in the workspace cannot be picked again');
    await page.locator('#capture-save').click();
    await drawerGone();
    const folderTabs = await page.evaluate(() => window.__mock.workspaces.list[0].items.filter((i) => i.exe?.endsWith('explorer.exe')).map((i) => `${i.id}:${i.tabOf ?? ''}`).join());
    check(folderTabs === 'a-0:,a-1:a-0,b-2:a-0', `a new explorer tab joins the explorer window already in the workspace (${folderTabs})`);

    // 同一支程式開了好幾個視窗：這套裡有幾項就只算幾個已加入（位置最近的），多開的那個勾得到
    const chromeCapture = (prefix, lefts) => page.evaluate(([p, list]) => {
      window.__mock.captured = {
        items: list.map((left, i) => ({ id: `${p}-${i}`, kind: 'app', title: `Chrome ${left}`, exe: 'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe', args: '', cwd: '', left, top: 0, width: 900, height: 700, state: 'normal' })),
        same: {},
      };
    }, [prefix, lefts]);
    await chromeCapture('g', [0, 1000]);
    await work.getByRole('button', { name: '加入目前的視窗' }).click();
    await page.waitForSelector('.drawer.open');
    await page.locator('#capture-save').click();
    await drawerGone();
    await chromeCapture('h', [0, 1000, 2000]);
    await work.getByRole('button', { name: '加入目前的視窗' }).click();
    await page.waitForSelector('.drawer.open');
    check(await captureBox('Chrome 0').isDisabled() && await captureBox('Chrome 1000').isDisabled() && !(await captureBox('Chrome 2000').isDisabled()) && await captureBox('Chrome 2000').isChecked(), 'a third window of a program with two items in the workspace can be added');
    await page.locator('#capture-save').click();
    await drawerGone();
    const chromes = await page.evaluate(() => window.__mock.workspaces.list[0].items.filter((i) => i.exe?.endsWith('chrome.exe')).map((i) => i.id).join());
    check(chromes === 'g-0,g-1,h-2', `the extra window is added as its own item (${chromes})`);

    // 加東西的按鈕在清單最上面那一列；手動新增收在「新增」選單裡，滑鼠、鍵盤都能用
    const addMenu = work.locator('.list-head').getByRole('button', { name: '新增' });
    check(await work.locator('.list-head').getByRole('button', { name: '加入目前的視窗' }).isVisible(), 'adding current windows is at the top of the list');
    await addMenu.click();
    const menuItems = page.getByRole('menu', { name: '新增' }).getByRole('menuitem');
    check((await menuItems.allInnerTexts()).join() === '程式,Claude,命令列' && await addMenu.getAttribute('aria-expanded') === 'true', 'the add menu lists program, Claude and command line');
    if (shotDir) await page.screenshot({ path: path.join(shotDir, 'workspace-add-menu-light.png') });
    await page.keyboard.press('Escape');
    check(!(await page.getByRole('menu').count()) && await addMenu.evaluate((b) => b === document.activeElement), 'Esc closes the menu and goes back to its button');
    await page.keyboard.press('ArrowDown');
    await page.keyboard.press('ArrowDown');
    check(await page.evaluate(() => document.activeElement.textContent) === 'Claude', 'arrow keys open the menu and move through it');
    await page.keyboard.press('Enter');
    await page.waitForSelector('.drawer.open');
    check(await page.locator('.drawer h2').innerText() === '新增 Claude' && !(await page.getByRole('menu').count()), 'picking from the menu opens a new item of that kind');
    await page.locator('.drawer').getByRole('button', { name: '取消' }).click();
    await drawerGone();
    await addMenu.click();
    await page.locator('.page-head').click();
    check(!(await page.getByRole('menu').count()), 'clicking elsewhere closes the menu');

    // 改名時清空：一樣用預設的名字，自己原本的名字不算被用掉
    await page.locator('.section', { hasText: '新增工作區 (2)' }).getByRole('button', { name: '編輯' }).click();
    await page.waitForSelector('.drawer.open');
    await page.locator('#ws-rename').fill('');
    await page.locator('#ws-rename-save').click();
    await drawerGone();
    const renamed = await page.evaluate(() => window.__mock.workspaces.list.map((w) => w.name).join());
    check(renamed === '上班,新增工作區,新增工作區 (2),下班', `clearing the name on rename falls back to the default name (${renamed})`);

    // 刪掉一套要先確認
    await page.locator('.section', { hasText: '下班' }).getByRole('button', { name: '編輯' }).click();
    await page.waitForSelector('.drawer.open');
    await page.locator('.drawer').getByRole('button', { name: '刪除' }).click();
    await page.getByRole('alertdialog').getByRole('button', { name: '刪除' }).click();
    await drawerGone();
    check(await page.evaluate(() => window.__mock.workspaces.list.map((w) => w.name).join()) === '上班,新增工作區,新增工作區 (2)', 'a workspace is deleted after confirming');

    // 一般：開機啟動失敗要顯示原因、開關回到關
    await page.locator('.nav-item[data-page="general"]').click();
    // 用 click 不用 check：失敗後開關會彈回「關」，check() 會一直等它變成「開」。
    await page.getByRole('checkbox', { name: '開機自動啟動' }).click({ force: true });
    await page.waitForSelector('.error-note');
    check((await page.locator('.error-note').innerText()).includes('寫不進登錄'), 'autostart failure shows reason');
    check(!(await page.getByRole('checkbox', { name: '開機自動啟動' }).isChecked()), 'autostart switch reverts');

    await page.getByRole('checkbox', { name: '自動更新' }).click({ force: true });
    check(await page.evaluate(() => window.__mock.config.autoUpdate) === false && await page.getByText('目前版本 0.1.0').isVisible(), 'auto update switch writes config and shows version');
    check((await page.locator('.sidebar-foot').innerText()).includes('0.1.0'), 'sidebar shows the version');

    // 跳出來的框（所有功能共用）：提醒音、全螢幕寫進設定
    await page.getByRole('checkbox', { name: '提醒音' }).click({ force: true });
    check(await page.evaluate(() => window.__mock.config.reminderSound) === false, 'reminder sound switch writes config');
    await page.getByRole('checkbox', { name: '全螢幕時照樣跳出來' }).click({ force: true });
    check(await page.evaluate(() => window.__mock.config.remindInFullscreen) === true, 'remind-in-fullscreen switch writes config');
    // 「稍後」的時間：點一下加入、由小排到大存起來，樣板上展開的那格跟著變；滿 6 個就不能再加，至少留 1 個
    const confirmDemo = page.locator('.box-demo', { hasText: '確認框' });
    const snoozeChip = (label) => page.getByRole('group', { name: '按「稍後」可以選' }).getByRole('button', { name: label, exact: true });
    const snoozed = () => page.evaluate(() => window.__mock.config.snoozeMinutes.join());
    await snoozeChip('10 分鐘').click();
    const shown = await confirmDemo.locator('.mock-card').nth(1).locator('.mock-btn').allInnerTexts();
    check(await snoozed() === '5,10,15,60' && shown.join() === '5 分鐘,10 分鐘,15 分鐘,1 小時', `a picked snooze time is saved in order and shows on the card (${await snoozed()} / ${shown})`);
    await snoozeChip('1 分鐘').click();
    await snoozeChip('2 小時').click();
    check(await snoozed() === '1,5,10,15,60,120' && await snoozeChip('3 分鐘').isDisabled() && (await confirmDemo.innerText()).includes('6/6'), 'six snooze times is the most');
    if (shotDir) await confirmDemo.screenshot({ path: path.join(shotDir, 'settings-snooze-light.png') });
    for (const label of ['1 分鐘', '10 分鐘', '15 分鐘', '1 小時', '2 小時']) await snoozeChip(label).click();
    check(await snoozed() === '5' && await snoozeChip('5 分鐘').isDisabled(), 'the last snooze time cannot be taken away');
    // 提示框：留多久寫進設定、樣板的倒數圈跟著跑；看看樣子在桌寵頭上跳一個
    const noticeDemo = page.locator('.box-demo', { hasText: '提示框' });
    await noticeDemo.getByRole('button', { name: '30 秒' }).click();
    check(await page.evaluate(() => window.__mock.config.noticeSecs) === 30 && (await noticeDemo.locator('.mock-close').getAttribute('style')).includes('30s'), 'notice time writes config and the sample counts it down');
    await noticeDemo.getByRole('button', { name: '看看樣子' }).click();
    check(await page.evaluate(() => window.__mock.calls.some((c) => c.cmd === 'testReminder' && c.style === 'notice')), 'notice preview shows a notice on the pet');

    // 外觀：系統是淺色時選「深色」整個畫面變深、寫進設定；選回「跟著系統」又變淺
    const rgb = (hex) => `rgb(${[1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16)).join(', ')})`;
    const pageBg = () => page.evaluate(() => getComputedStyle(document.body).backgroundColor);
    await page.getByRole('button', { name: '深色' }).click();
    check(await page.evaluate(() => window.__mock.config.colorScheme) === 'dark' && await pageBg() === rgb(tokens.color.dark.surface), 'picking dark writes config and turns the page dark on a light system');
    if (shotDir) await page.screenshot({ path: path.join(shotDir, 'settings-general-forced-dark.png') });
    await page.getByRole('button', { name: '跟著系統' }).click();
    check(await page.evaluate(() => window.__mock.config.colorScheme) === 'system' && await pageBg() === rgb(tokens.color.light.surface), 'following the system turns it light again');

    // 檢查更新：查到新版、下載好 → 按鈕變成「現在更新」，按下去叫核心換新版
    await page.getByRole('button', { name: '檢查更新' }).click();
    await page.getByRole('button', { name: '現在更新' }).waitFor();
    check(await page.getByText('新版 0.2.0 準備好了').isVisible(), 'check for updates shows the downloaded version');
    if (shotDir) await page.screenshot({ path: path.join(shotDir, 'settings-update-ready-light.png') });
    await page.getByRole('button', { name: '現在更新' }).click();
    check(await page.evaluate(() => window.__mock.calls.some((c) => c.cmd === 'apply_update')), 'update now asks the core to apply it');

    if (shotDir) await page.screenshot({ path: path.join(shotDir, 'settings-general-light.png') });

    // 功能開關在功能頁的標題旁：關掉提醒 → 那頁只剩關閉狀態、側邊欄變淡；同一個開關開回來
    await page.locator('.nav-item[data-page="reminders"]').click();
    await page.getByRole('checkbox', { name: '提醒', exact: true }).click({ force: true });
    check(await page.evaluate(() => window.__mock.config.features.reminders) === false, 'turning a feature off writes config');
    check(await page.getByText('提醒已關閉').isVisible() && !(await page.getByRole('button', { name: '新增提醒' }).count()), 'turned-off feature page shows only the off state');
    check(await page.locator('.nav-item[data-page="reminders"].off').count() === 1, 'turned-off feature is dimmed in the sidebar');
    if (shotDir) await page.screenshot({ path: path.join(shotDir, 'settings-feature-off-light.png') });
    await page.getByRole('checkbox', { name: '提醒', exact: true }).click({ force: true });
    check(await page.evaluate(() => window.__mock.config.features.reminders) === true && !(await page.getByText('提醒已關閉').isVisible()) && await page.getByRole('tablist').isVisible(), 'feature turned back on from its page');
    check(await page.locator('.nav-item[data-page="reminders"].off').count() === 0, 'sidebar no longer dimmed');
    await page.locator('.nav-item[data-page="general"]').click();

    // 核心沒在跑：橫幅出現、要核心的按鈕停用
    await page.evaluate(() => { window.__mock.running = false; });
    await page.waitForSelector('#core-banner:not([hidden])', { timeout: 5000 });
    await page.locator('.nav-item[data-page="windows"]').click();
    check(await page.getByRole('button', { name: '記住目前位置' }).isDisabled(), 'core-dependent button disabled when core stopped');
  }

  await page.locator('.nav-item[data-page="reminders"]').click();
  if (shotDir) await page.screenshot({ path: path.join(shotDir, `settings-reminders-${scheme}.png`) });
  if (shotDir) {
    await page.locator('#tab-days').click();
    await page.screenshot({ path: path.join(shotDir, `settings-days-${scheme}.png`) });
    const official = page.locator('.section', { hasText: '國定假日與補班' });
    await official.screenshot({ path: path.join(shotDir, `official-days-${scheme}.png`) });
    await page.locator('#tab-anniversaries').click();
    await page.locator('#tab-days').hover();
    await page.screenshot({ path: path.join(shotDir, `settings-anniversaries-${scheme}.png`) });
    const anniversaries = page.locator('.tab-panel');
    await anniversaries.screenshot({ path: path.join(shotDir, `anniversaries-${scheme}.png`) });
    // 其他樣子（只截圖用）：今天就是、暫停中、一筆都沒有。
    await page.evaluate(() => {
      state.file.anniversaries.push({ ...structuredClone(state.file.anniversaries[0]), id: 'paused', title: '爸爸生日', enabled: false });
      state.anniversaryInfo.paused = { ...state.anniversaryInfo.mom };
      state.anniversaryInfo.mom = { ...state.anniversaryInfo.mom, daysLeft: 0 };
      render();
    });
    await anniversaries.screenshot({ path: path.join(shotDir, `anniversaries-today-paused-${scheme}.png`) });
    await page.evaluate(() => { state.file.anniversaries = []; render(); });
    await anniversaries.screenshot({ path: path.join(shotDir, `anniversaries-empty-${scheme}.png`) });
    await page.locator('#tab-days').click();
    await official.getByRole('checkbox').first().click({ force: true });
    await official.getByRole('button', { name: '全部開啟' }).hover();
    await official.screenshot({ path: path.join(shotDir, `official-days-one-off-hover-${scheme}.png`) });
  }
  if (shotDir) {
    // 天氣頁的幾個樣子（只截圖用）：還沒選地點、授權碼還沒填、授權碼不對。
    const weather = async (name) => page.screenshot({ path: path.join(shotDir, `settings-weather-${name}-${scheme}.png`) });
    await page.evaluate(() => { state.config.features.weather = true; state.config.weatherTown = ''; state.config.weatherSource = 'openMeteo'; });
    await page.locator('.nav-item[data-page="weather"]').click();
    await weather('new');
    await page.evaluate(() => { state.config.weatherTown = '66000060'; state.config.weatherSource = 'cwa'; state.cwaKey = { tail: null, editing: false, saving: false, error: '' }; render(); });
    await page.getByLabel('授權碼').focus();
    await weather('key-empty');
    await page.evaluate(() => { state.cwaKey.error = '授權碼不對，再複製一次看看'; render(); });
    await weather('key-error');
    await page.evaluate(async () => { window.__mock.forecastError = 'noKey'; await refreshForecast(); render(); });
    await weather('forecast-error');
    await page.evaluate(async () => { window.__mock.forecastError = null; await refreshForecast(); render(); });
    // 圖示是 CSS 遮罩，第一次用到的那幾張（雲、雨）晚一拍才載入。
    await page.waitForLoadState('networkidle');
    await weather('forecast');
    await page.locator('.forecast').getByRole('button', { name: '明天' }).click();
    await page.waitForLoadState('networkidle');
    await page.locator('.forecast .fc-col').nth(14).hover();
    await weather('forecast-tomorrow-hover');
    await page.locator('.forecast .fc-col').nth(0).hover();
    await weather('forecast-hover-edge');
    await page.evaluate(() => { state.weatherDay = 'today'; render(); });
    await page.evaluate(() => { state.config.weatherSource = 'openMeteo'; state.locate = { busy: false, error: 'denied' }; render(); });
    await weather('locate-denied');
    await page.evaluate(() => { state.locate = { busy: true, error: null }; render(); });
    await weather('locate-busy');
    await page.evaluate(() => { state.locate = { busy: false, error: 'outsideTaiwan' }; render(); });
    await page.getByRole('button', { name: '目前位置' }).hover();
    await weather('locate-outside-hover');
    await page.evaluate(() => { state.locate = { busy: false, error: null }; render(); });
  }

  // 截圖：點快捷鍵那格錄新的組合（按鍵由設定程式那邊接，這裡用事件代替按鍵）
  await page.locator('.nav-item[data-page="snip"]').click();
  await page.waitForFunction(() => state.page === 'snip');
  const hotkeyButton = page.getByRole('button', { name: '截圖快捷鍵' });
  if (scheme === 'light') {
    const press = async (payload) => {
      await hotkeyButton.click();
      await page.evaluate((p) => window.__mock.emit('hotkey-recorded', p), payload);
      await page.waitForFunction(() => !state.recording);
    };
    check((await hotkeyButton.innerText()).trim() === 'F1', 'the snip hotkey shows the configured key');
    await hotkeyButton.click();
    check((await hotkeyButton.innerText()).includes('按下新的組合鍵') && await page.evaluate(() => window.__mock.calls.at(-1).cmd === 'record_hotkey_start'), 'clicking the hotkey starts recording');
    await page.evaluate(() => window.__mock.emit('hotkey-recorded', { kind: 'key', text: 'Ctrl+Shift+A' }));
    await page.waitForFunction(() => !state.recording);
    check(await page.evaluate(() => window.__mock.config.snipKey) === 'Ctrl+Shift+A', 'a recorded combination is saved');
    // 不能用的不存，原因寫在那一列
    await press({ kind: 'key', text: 'F2' });
    check(await page.evaluate(() => window.__mock.config.snipKey) === 'Ctrl+Shift+A' && (await page.getByRole('alert').innerText()).includes('被別的程式用走了'), 'a key taken by another program is not saved and says why');
    await press({ kind: 'key', text: 'Q' });
    check((await page.getByRole('alert').innerText()).includes('跟打字撞到'), 'a plain letter is refused because it clashes with typing');
    await press({ kind: 'key', text: 'F3' });
    check(await page.evaluate(() => window.__mock.config.snipKey) === 'Ctrl+Shift+A' && (await page.getByRole('alert').innerText()) === '跟「釘圖快捷鍵」一樣了，換一組試試', 'the pin hotkey cannot be reused for the snip hotkey, and it says which one');
    await press({ kind: 'key', text: 'Shift+F3' });
    check(await page.evaluate(() => window.__mock.config.snipKey) === 'Ctrl+Shift+A' && (await page.getByRole('alert').innerText()).includes('藏起全部釘圖'), 'the hide-pins hotkey cannot be reused either');
    // Esc = 不錄了，原本的留著；點別的地方也是
    await press({ kind: 'cancel' });
    check(await page.evaluate(() => window.__mock.config.snipKey) === 'Ctrl+Shift+A' && (await hotkeyButton.innerText()).replace(/\s/g, '') === 'CtrlShiftA', 'Esc stops recording and keeps the old key');
    await hotkeyButton.click();
    await page.locator('h1').click();
    check(await page.evaluate(() => !state.recording && window.__mock.calls.at(-1).cmd === 'record_hotkey_stop'), 'clicking elsewhere stops recording');
    // 柚伴開著時發現被別的程式佔走：寫進 hotkeys.json，畫面跟著標出來
    await page.evaluate(() => { window.__mock.hotkeyStatus = ['Ctrl+Shift+A']; window.__mock.emit('data-changed', 'hotkeys'); });
    await page.getByRole('alert').waitFor();
    check((await page.getByRole('alert').innerText()).includes('被別的程式用走了'), 'a hotkey the pet could not register is flagged');
    await page.locator('.setting', { has: hotkeyButton }).getByRole('button', { name: '清除' }).click();
    check(await page.evaluate(() => window.__mock.config.snipKey) === null && (await hotkeyButton.innerText()).includes('不用快捷鍵') && !(await page.getByRole('alert').count()), 'clearing the hotkey turns it off');
    // 快速存檔的資料夾：沒挑過也打得開（設定程式那邊會先建好）
    await page.getByRole('button', { name: '打開' }).click();
    check(await page.evaluate(() => JSON.stringify(window.__mock.calls.at(-1))) === JSON.stringify({ cmd: 'open_quick_save_dir', chosen: null }), 'the open button opens the quick-save folder');
    // 側邊欄：截圖底下列出這頁的分段，點了捲過去、那一項亮起來；只有一段的頁面（工作區）不列
    const subnav = page.locator('.nav-item[data-page="snip"] + .subnav');
    check(JSON.stringify(await subnav.locator('.subnav-item').allInnerTexts()) === JSON.stringify(['快捷鍵', '截進去的東西', '存檔']), 'the sidebar lists the sections of the current page under it');
    await page.setViewportSize({ width: 1000, height: 560 });
    await subnav.getByRole('button', { name: '存檔' }).click();
    await page.waitForFunction(() => { const s = document.querySelector('section[data-sub="存檔"]').getBoundingClientRect(); return s.bottom <= innerHeight; });
    check(await subnav.locator('[aria-current]').innerText() === '存檔', 'clicking a section in the sidebar scrolls to it and marks it');
    await page.setViewportSize({ width: 1000, height: 700 });
    await page.locator('.nav-item[data-page="workspaces"]').click();
    check(await page.locator('.subnav').count() === 0, 'a page without sections lists nothing under it');
    await page.locator('.nav-item[data-page="snip"]').click();
    await page.evaluate(() => { window.__mock.hotkeyStatus = []; state.config.snipKey = 'F2'; state.hotkeyError = { snipKey: 'taken' }; render(); });
  }
  if (shotDir) {
    await page.screenshot({ path: path.join(shotDir, `settings-snip-${scheme}.png`) });
    await hotkeyButton.hover();
    const hotkeyCard = page.locator('.card', { has: hotkeyButton });
    await hotkeyCard.screenshot({ path: path.join(shotDir, `settings-snip-hover-${scheme}.png`) });
    await hotkeyButton.click();
    await hotkeyCard.screenshot({ path: path.join(shotDir, `settings-snip-recording-${scheme}.png`) });
    await page.evaluate(() => window.__mock.emit('hotkey-recorded', { kind: 'cancel' }));
  }
  // 連點：預設關著；「點幾次」只在點固定次數時出現，次數、間隔超出範圍拉回來；停止可以用同一個鍵或另一個鍵
  await page.locator('.nav-item[data-page="clicker"]').click();
  await page.waitForFunction(() => state.page === 'clicker');
  if (scheme === 'light') {
    check(await page.getByText('連點已關閉').isVisible(), 'the clicker starts off');
    await page.evaluate(() => { state.config.snipKey = 'F4'; state.hotkeyError = {}; });
    await page.locator('.page-head .switch').click();
    await page.waitForFunction(() => window.__mock.config.features.clicker === true);
    check(await page.evaluate(() => window.__mock.config.clickerKey) === null && (await page.getByRole('alert').innerText()) === '跟「截圖」頁的「截圖快捷鍵」一樣了，換一組試試', 'turning the clicker on gives up its key that the snip hotkey took meanwhile, and says why');
    await page.evaluate(() => { state.config.snipKey = 'F1'; });
    await page.getByRole('button', { name: '開始連點' }).click();
    await page.evaluate(() => window.__mock.emit('hotkey-recorded', { kind: 'key', text: 'F4' }));
    await page.waitForFunction(() => window.__mock.config.clickerKey === 'F4');
    const count =page.getByRole('spinbutton', { name: '點幾次' });
    check(await count.inputValue() === '10', 'burst mode shows the click count');
    await count.fill('500');
    await count.press('Enter');
    await page.waitForFunction(() => window.__mock.config.clickerCount === 100);
    check(await count.inputValue() === '100', 'a count past the range is pulled back to the end of it');
    const gap = page.getByRole('spinbutton', { name: '每下間隔' });
    check(await gap.inputValue() === '100', 'the interval is in milliseconds');
    await gap.fill('-5');
    await gap.press('Enter');
    await page.waitForFunction(() => window.__mock.config.clickerIntervalMs === 0);
    check(await gap.inputValue() === '0', 'the interval can be 0: no wait between clicks');
    await page.getByRole('button', { name: '一直點到按停' }).click();
    await page.waitForFunction(() => window.__mock.config.clickerMode === 'repeat');
    check(!(await page.getByRole('spinbutton', { name: '點幾次' }).count()) && await page.getByRole('spinbutton', { name: '每下間隔' }).count() === 1, 'repeat mode keeps the interval but not the count');
    await page.getByRole('button', { name: '右鍵' }).click();
    check(await page.evaluate(() => window.__mock.config.clickerButton) === 'right', 'the button choice is saved');
    check(!(await page.getByRole('button', { name: '停止連點' }).count()), 'one key starts and stops by default');
    await page.getByRole('button', { name: '分開兩個鍵' }).click();
    await page.waitForFunction(() => state.recording === 'clickerStopKey');
    await page.evaluate(() => window.__mock.emit('hotkey-recorded', { kind: 'key', text: 'F6' }));
    await page.waitForFunction(() => window.__mock.config.clickerStopKey === 'F6');
    if (shotDir) await page.screenshot({ path: path.join(shotDir, `settings-clicker-split-${scheme}.png`) });
    await page.getByRole('button', { name: '同一個鍵' }).click();
    await page.waitForFunction(() => window.__mock.config.clickerStopKey === null);
    await page.getByRole('button', { name: '分開兩個鍵' }).click();
    await page.evaluate(() => window.__mock.emit('hotkey-recorded', { kind: 'cancel' }));
    await page.waitForFunction(() => !state.recording);
    check(await page.getByRole('button', { name: '同一個鍵' }).getAttribute('aria-pressed') === 'true', 'no key recorded: still one key');
    const clickerKey = page.getByRole('button', { name: '開始連點' });
    await clickerKey.click();
    await page.evaluate(() => window.__mock.emit('hotkey-recorded', { kind: 'key', text: 'F3' }));
    await page.waitForFunction(() => !state.recording);
    check(await page.evaluate(() => window.__mock.config.clickerKey) === 'F4' && (await page.getByRole('alert').innerText()) === '跟「截圖」頁的「釘圖快捷鍵」一樣了，換一組試試', 'the clicker cannot take a snip hotkey, and it names the page');
    // 關掉再打開：自己設的鍵還在；被別的程式佔走的，打開時就標出來
    await page.evaluate(() => { state.config.clickerKey = 'F2'; });
    await page.locator('.page-head .switch').click();
    await page.waitForFunction(() => window.__mock.config.features.clicker === false);
    await page.locator('.page-head .switch').click();
    await page.waitForFunction(() => window.__mock.config.features.clicker === true);
    check(await page.evaluate(() => window.__mock.config.clickerKey) === 'F2' && (await page.getByRole('alert').innerText()).includes('被別的程式用走了'), 'turning a feature off and on keeps its own key, and a key another program took is flagged right away');
    await page.evaluate(() => { state.hotkeyStatus = []; state.hotkeyError = {}; state.config.clickerKey = 'F4'; state.config.clickerMode = 'burst'; state.config.clickerCount = 10; state.config.clickerButton = 'left'; render(); });
  }
  if (shotDir) {
    await page.evaluate(() => { state.config.features.clicker = true; render(); });
    await page.screenshot({ path: path.join(shotDir, `settings-clicker-${scheme}.png`) });
  }
  check(errors.length === 0, `no page errors (${scheme}) ${errors.join(' | ')}`);
  await ctx.close();
}
await browser.close();
server.close();
console.log(failures ? `${failures} failed` : 'all passed');
process.exit(failures ? 1 : 0);
