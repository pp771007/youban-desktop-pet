// 設定畫面截圖：不開設定程式、不碰真的設定，用 harness 的假後端開 ui/index.html，走到要看的地方截圖。
// 跑法：node crates/petsettings/ui-tests/shoot.mjs <out.png> [選項]
//   --page <頁>          pets gallery general reminders windows workspaces focus relay weather snip clicker（預設 pets）
//   --sub <段落標題>      捲到那一段（側邊欄的子分類），例 --sub 存檔
//   --theme light|dark|both   both 會上下排成一張（預設 light）
//   --config '<json>'    蓋過假後端的設定，例 '{"features":{"weather":true}}'
//   --click <選擇器>      截圖前依序點（可以給好幾次），例如打開對話框
//   --eval '<js>'        截圖前在頁面裡跑（可以直接改 state 再 render()）
//   --el <選擇器>         只截這個元件（第一個符合的）；沒給就截整個視窗
//   --states             配 --el：一般／滑過／按下／鍵盤焦點並排，每個主題一列（改了按鈕要看的那組）
//   --full               整頁，不只視窗看得到的部分
//   --size 1000x700      視窗大小；--scale 2 用兩倍像素截（看細節）
// 選擇器是 Playwright 的寫法，可以用文字：'button:has-text("儲存")'、'text=完成'。
// 頁面上有 JavaScript 錯誤時一樣會存圖，但結束碼是 1、錯誤印在 stderr。

import { chromium } from 'playwright';
import { writeFile } from 'node:fs/promises';
import { mockBackend, serveUi, tokens } from './harness.mjs';

// 同 settings.test.mjs 的視窗大小。
const DEFAULT_SIZE = '1000x700';
// 點完、捲完等畫面停下來：最長的動畫（tokens.json 的 motion.slow）再多等一點。
const SETTLE_MARGIN_MS = 80;
const SETTLE_MS = tokens.motion.slow + SETTLE_MARGIN_MS;
// --states 截元件時四周多留的像素：焦點框、陰影畫在元件外面。
const STATE_PAD = 8;
const STATES = ['normal', 'hover', 'pressed', 'focus'];
// 選擇器對不到東西時多久放棄（Playwright 預設等 30 秒；畫面是假資料，該有的一開就有）。
const LOCATE_TIMEOUT_MS = 5000;

function usage() {
  console.error('usage: node shoot.mjs <out.png> [--page p] [--sub title] [--theme light|dark|both] [--config json] [--click sel]... [--eval js] [--el sel] [--states] [--full] [--size WxH] [--scale n]');
  process.exit(2);
}

function parseArgs(argv) {
  const opts = { page: 'pets', theme: 'light', config: {}, clicks: [], size: DEFAULT_SIZE, scale: 1 };
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    const value = () => argv[++i] ?? usage();
    if (a === '--page') opts.page = value();
    else if (a === '--sub') opts.sub = value();
    else if (a === '--theme') opts.theme = value();
    else if (a === '--config') opts.config = JSON.parse(value());
    else if (a === '--click') opts.clicks.push(value());
    else if (a === '--eval') opts.eval = value();
    else if (a === '--el') opts.el = value();
    else if (a === '--states') opts.states = true;
    else if (a === '--full') opts.full = true;
    else if (a === '--size') opts.size = value();
    else if (a === '--scale') opts.scale = Number(value());
    else if (!a.startsWith('--') && !opts.out) opts.out = a;
    else usage();
  }
  if (!opts.out || !['light', 'dark', 'both'].includes(opts.theme) || (opts.states && !opts.el)) usage();
  return opts;
}

/** 走到要看的地方：開頁 → 捲到段落 → 依序點 → 跑 --eval。 */
async function open(browser, url, scheme, opts) {
  const [width, height] = opts.size.split('x').map(Number);
  const ctx = await browser.newContext({ viewport: { width, height }, colorScheme: scheme, locale: 'zh-TW', deviceScaleFactor: opts.scale });
  ctx.setDefaultTimeout(LOCATE_TIMEOUT_MS);
  const page = await ctx.newPage();
  const errors = [];
  page.on('pageerror', (e) => errors.push(e.message));
  await page.addInitScript(mockBackend, tokens);
  await page.addInitScript(({ pageName, patch }) => {
    localStorage.setItem('lastPage', pageName);
    const merge = (dst, src) => {
      for (const [k, v] of Object.entries(src)) {
        if (v && typeof v === 'object' && !Array.isArray(v) && dst[k] && typeof dst[k] === 'object') merge(dst[k], v);
        else dst[k] = v;
      }
    };
    merge(window.__mock.config, patch);
  }, { pageName: opts.page, patch: opts.config });
  await page.goto(url);
  await page.waitForFunction(() => document.querySelector('#page')?.childElementCount > 0);
  await page.evaluate(() => document.fonts.ready);
  if (opts.sub) {
    await page.locator(`.subnav-item[data-sub="${opts.sub}"]`).click();
    // 側邊欄是平滑捲動，這裡直接跳過去。
    await page.evaluate((t) => document.querySelector(`#page section[data-sub="${t}"]`).scrollIntoView({ block: 'start' }), opts.sub);
  }
  for (const sel of opts.clicks) await page.locator(sel).first().click();
  if (opts.eval) await page.evaluate(opts.eval);
  await page.waitForTimeout(SETTLE_MS);
  return { ctx, page, errors };
}

/** 元件在四種狀態下的樣子；每種之前先把滑鼠移開、放掉焦點。 */
async function shootStates(page, selector) {
  const el = page.locator(selector).first();
  await el.scrollIntoViewIfNeeded();
  const box = await el.boundingBox();
  const clip = { x: box.x - STATE_PAD, y: box.y - STATE_PAD, width: box.width + 2 * STATE_PAD, height: box.height + 2 * STATE_PAD };
  const cells = [];
  for (const state of STATES) {
    await page.mouse.move(0, 0);
    await page.evaluate(() => document.activeElement?.blur());
    if (state === 'hover' || state === 'pressed') await el.hover();
    if (state === 'pressed') await page.mouse.down();
    if (state === 'focus') {
      // 先按一個不做事的鍵，瀏覽器才會當成鍵盤操作、畫出焦點框（:focus-visible）。
      await page.keyboard.press('Shift');
      await el.focus();
    }
    await page.waitForTimeout(SETTLE_MS);
    cells.push({ label: state, png: await page.screenshot({ clip }) });
    // 在元件外放開，才不會變成一次點擊。
    if (state === 'pressed') {
      await page.mouse.move(0, 0);
      await page.mouse.up();
    }
  }
  return cells;
}

/** 好幾張排成一張表：每個主題一列，灰底看得出邊緣。 */
async function compose(browser, rows) {
  const page = await browser.newPage();
  const img = (c) => `<figure><img src="data:image/png;base64,${c.png.toString('base64')}"><figcaption>${c.label}</figcaption></figure>`;
  const columns = Math.max(...rows.map((r) => r.cells.length));
  await page.setContent(`<style>
    body { margin: 0; background: #808080; font: 12px sans-serif; color: #fff; }
    #sheet { display: inline-grid; grid-template-columns: auto repeat(${columns}, auto); gap: 8px; padding: 8px; align-items: center; }
    figure { margin: 0; } figcaption { text-align: center; } img { display: block; }
  </style><div id="sheet">${rows.map((r) => `<div>${r.label}</div>${r.cells.map(img).join('')}`).join('')}</div>`);
  const png = await page.locator('#sheet').screenshot();
  await page.close();
  return png;
}

const opts = parseArgs(process.argv.slice(2));
const server = await serveUi();
const browser = await chromium.launch({ headless: true });
const rows = [];
const errors = [];
try {
  for (const scheme of opts.theme === 'both' ? ['light', 'dark'] : [opts.theme]) {
    const { ctx, page, errors: pageErrors } = await open(browser, server.url, scheme, opts);
    let cells;
    if (opts.states) cells = await shootStates(page, opts.el);
    else if (opts.el) cells = [{ label: '', png: await page.locator(opts.el).first().screenshot() }];
    else cells = [{ label: '', png: await page.screenshot({ fullPage: Boolean(opts.full) }) }];
    rows.push({ label: scheme, cells });
    errors.push(...pageErrors);
    await ctx.close();
  }
  const single = rows.length === 1 && rows[0].cells.length === 1;
  await writeFile(opts.out, single ? rows[0].cells[0].png : await compose(browser, rows));
  console.log(opts.out);
} finally {
  await browser.close();
  server.close();
}
for (const e of errors) console.error(`page error: ${e}`);
process.exit(errors.length ? 1 : 0);
