# 開發

- 規劃與技術選型：[PLAN.md](PLAN.md)
- 視覺與 UI 設計系統：[design-system.md](design-system.md)
- 桌寵包規範：[pet-pack-spec.md](pet-pack-spec.md)
- 做桌寵圖的提示詞：[pet-art-prompts.md](pet-art-prompts.md)；其他圖（畫風、道具、圖示）：[art-prompts.md](art-prompts.md)

## 組成

| 資料夾 | 是什麼 |
|---|---|
| `crates/petcore` | 桌寵本體（常駐）：桌寵視窗、頭上的框、功能模組、托盤 |
| `crates/petsettings` | 設定程式（Tauri，用到才開） |
| `crates/petkit` | 共用：桌寵包、提醒排程、辦公日曆、設定檔、檔案位置 |
| `crates/petsim` | 桌寵怎麼動、每一格畫什麼在哪裡（動作、時間軸、縮放對齊、點心、特效）。桌寵本體和 `petplay` 都用這一份，不能用到 Windows 的東西 |
| `crates/petplay` | 命令列工具：在 Linux／macOS 也能把桌寵包的動作演出來看，給做桌寵包的人用 |
| `design/tokens.json` | 設計參數唯一來源（顏色、間距、圓角、字級、動畫） |
| `pets/` | 桌寵包，放進一個資料夾就多一隻；每隻都要有 `thumb.png`（`python scripts/art/thumb.py pets/<桌寵>`，見下面「內建桌寵怎麼發」） |
| `crates/petcore/assets/` | 點心、球、表情符號的圖與程式圖示（編進執行檔） |
| `data/holidays/` | 內建的人事總處辦公日曆（執行時每週自動下載更新） |

## 執行

```
cargo build
target\debug\Youban.exe           # 桌寵（crate 名稱是 petcore）
target\debug\YoubanSettings.exe   # 設定（crate 名稱是 petsettings；也可以從桌寵右鍵選單開）
```

日常改完要看，用 `scripts\dev.ps1`（從 Git Bash 叫是 `powershell -NoProfile -File scripts/dev.ps1 …`）：

| 指令 | 用途 |
|---|---|
| `restart [-Isolated] [-Fresh] [-Release]` | 整個專案一起編（核心與設定程式要一起新；編的時候舊的照常跑）→ 關掉舊的 → 開起來 → 等它能接指令 → 印狀態。`start`、`stop` 只做其中一段 |
| `status` | 印目前狀態（同 `Youban.exe --status`） |
| `log [-Tail 40]`、`wait-log <文字> [-Timeout 30]` | 看 log；等 log 出現含這段文字的一行（往前算 5 秒，剛觸發的也算；文字用英文那段比較穩） |

平常開法是用檔案總管開，拿到桌面的乾淨環境：從 Claude Code 這類工具直接開，柚伴會繼承工具的環境變數（`NO_COLOR`、`CLAUDE_CODE_*`），牠開出來的程式也跟著變。
`-Isolated` 是給自己實測的：資料放 `.scratch\pet-home`，不動真正的設定與狀態，並當作使用者一直在（不睡著、照常講話、提示框照常倒數）；`-Fresh` 先清空那個資料夾。背後是兩個環境變數，直接設也可以：

| 環境變數 | 作用 |
|---|---|
| `YOUBAN_DESKTOP_PET_HOME` | 設定、狀態、log 全放在這個資料夾底下（`petkit::paths::HOME_VAR`）。認證管理員、開機啟動的登錄值還是跟正式的同一份 |
| `YOUBAN_DESKTOP_PET_USER_PRESENT` | 當作使用者一直在電腦前（`app.rs` 的 `idle_input_secs`） |

開發版也不開主控台視窗。即時 log：`Get-Content -Wait -Encoding UTF8 $env:LOCALAPPDATA\youban-desktop-pet\logs\petcore.log`（超過 1MB 換成 `.log.old`，只留一份）。

`Youban.exe` 的其他用法：

| 指令 | 用途 |
|---|---|
| `--send '{"cmd":"testReminder"}'` | 送指令給執行中的桌寵（指令名稱見 `petkit::ipc`）。`demo` 讓牠馬上演某個動作；每個動作輪流演一遍用 `sh scripts/demo-all.sh [輪數]`；`{"cmd":"eat","paths":[…]}` 當作把那些檔案拖到牠身上，框上的鈕用 `cardAction` 按 |
| `--status` | 印出執行中桌寵的狀態（JSON，非 ASCII 換成 `\uXXXX`）：在做什麼、框、講的話、每個看得到的視窗在哪（`windows`，排前面的在上面）、資料放在哪（`dataDir`） |
| `--shot <out.png> [#RRGGBB]` | 把桌寵現在畫面上的樣子（桌寵、框、泡泡、球、釘圖…）照上下順序合成一張 PNG；不擷取螢幕，拍不到其他視窗。底色省略是透明 |
| `--record <資料夾> <秒數>` | 同 `--shot`，但連拍成 25fps 的透明底 PNG 序列（最長 30 秒），錄好時資料夾裡多一個 `done`；只清掉資料夾裡上一次錄的 `000.png`…與 `done`。要給人看用 `sh scripts/record-video.sh [-t 秒數] '<要 --send 的 JSON>' …`：開始錄、依序送出指令、轉成 mp4（換桌寵的過場、講話泡泡、框這些 `--frames` 錄不到的） |
| `--confirm\|--notice <話> […]` | 傳話（給 AI 和其他程式用）；參數、結束碼、給 AI 的用法都在 `--relay-help`（`main.rs` 的 `relay_help`，印出來的字要維持純 ASCII，原因寫在那裡） |
| `--autostart on\|off\|status` | 開機自動啟動（寫進目前使用者的「執行」登錄，不用系統管理員權限；設定 →「一般」的開關也是這個） |
| `--snapshot <out.png> [dpi]` | 不開視窗，輸出各狀態的桌寵截圖 |
| `--snapshot-cards <out.png> [dpi]` | 不開視窗，輸出確認框、提示框等各種框（淺色＋深色）、講話泡泡、點心與球 |
| `--frames <資料夾> [dpi] [桌寵] [動作]` | 不開視窗，每個動作輸出 25fps 的 PNG 序列（全部要一分多鐘；給動作名稱的一段就只輸出那些，桌寵用預設的話那格給 `""`）。要給人看用 `sh scripts/frames-video.sh -a <動作>`，疊底色、裁好轉成 mp4 |
| `--slice <多格圖.png> <桌寵> <名稱…>` | 把 AI 一次畫的多個姿勢自動切成單張，放進桌寵包（名稱寫 `-` 的那格不要）；切完還要調色、削外框，流程見 `art-prompts.md` 的「拿到圖之後」 |
| `--soak <秒>` | 記憶體壓力測試，結果寫到 `%LOCALAPPDATA%\youban-desktop-pet\soak-result.json` |

沒有 Windows 時用 `petplay` 看桌寵包的動作（輸出跟 `--frames` 一樣的 PNG 序列；`frames-video.sh` 在 Linux／macOS 會自動改用它）：

```
cargo build --release -p petplay
target/release/petplay pets/<桌寵> <輸出資料夾> [動作] [--dpi 192]
target/release/petplay --list     # 動作名稱
```

演的程式跟柚伴是同一份（`petsim`），只有「把圖貼上去」各自做：柚伴用 Direct2D，`petplay` 自己算，邊緣像素的深淺會差一點點，位置和時間不會。小蟲、撞牆的紅光、抽籤是柚伴才有的，`petplay` 不演。改了 `petsim` 或貼圖的寫法，拿改之前的 `--frames` 輸出逐格比過，才知道桌寵本體有沒有變。

## 發版

1. `Cargo.toml` 的版本號加一（`cargo update --workspace` 跟著更新 `Cargo.lock`），commit，在本機打 tag，訊息寫給玩家看的更新說明（會變成 Release 的說明）：

   ```
   git tag -a v0.2.0 -m "新增：……"
   ```

2. **先只推 main**（`git push origin main`），等 GitHub Actions 的 `ci.yml` 跑完測試。不用在本機先跑：CI 是乾淨環境，只看得到 commit 進去的檔案。
3. **CI 綠了才推 tag**（`git push origin v0.2.0`）。紅了就不推，修好再來；tag 還沒公開，本機刪掉重打就好。已經推出去的 tag 不要再動。
4. `release.yml` 會在 Windows 機器上打包、發 Release，掛上安裝版 `youban-desktop-pet-setup-<版本>.exe`（`installer/youban.iss`，Inno Setup）、免安裝版 `youban-desktop-pet-<版本>.zip`，各附一個 `.sha256`，說明最後自動附上驗證碼；另外每隻內建桌寵（預設那隻以外）各掛一個 `pet-<id>.zip`。
   它不重跑測試，而是先等同一個 commit 在 `ci.yml` 的結果：綠了才打包，紅了就停（main 和 tag 一起推也一樣，只是多等幾分鐘）；那個 commit 沒有 CI 紀錄才自己測。tag 跟 `Cargo.toml` 版號對不上也直接失敗，不會發。

想先確認建置沒壞：Actions 頁手動 Run workflow，只打包（zip 留在執行紀錄），不發 Release。
本機打包：`powershell -File scripts\package.ps1`（產生 zip；有裝 Inno Setup 6.5 以上才會一起做安裝程式）。不想裝進系統的話，Inno Setup 的安裝檔可以 `/PORTABLE=1 /CURRENTUSER /DIR=<資料夾>` 解到任何地方，再把 `$env:ISCC` 指到裡面的 `ISCC.exe`。
在 Git Bash 裡跑會叫到 GNU tar 而失敗，請從 PowerShell 跑。

柚伴每次啟動和之後每天看一次最新的 Release，有新版就自動下載、找空檔換上（設定 →「一般」可以關）。安裝版下載安裝程式在背景安靜地裝，免安裝版下載 zip 直接換檔。
### 內建桌寵怎麼發

安裝包裡只有預設那隻（`petkit::config::DEFAULT_PET`）帶動作圖。其他隻只帶 `pet.json`、`thumb.png` 和 `frames.sha256`（這一版動作圖的雜湊），動作圖打包成同一個 Release 的 `pet-<id>.zip`，使用者在設定裡第一次選它時才下載（`petkit::pet_download`）。新版改了某隻的圖，雜湊就會變，下載過的人會在背景重抓，舊圖先照用。
repo 的 `pets/` 一律放完整的桌寵包，開發時跑的就是完整版，不會下載。

### 給 AI 的製作包

設定 →「圖鑑」→「新增桌寵」的「下載給 AI 的製作包」抓的是同一個 Release 的 `ai-pet-kit.zip`（`petkit::pet_download::download_kit`），存到使用者的「下載」。
`scripts\package.ps1` 打包：桌寵包規範、`pet-art-prompts.md`、水豚整隻、檢查工具，還有工具會讀的那幾個引擎原始檔。資料夾結構跟 repo 一樣，規範裡的指令才能照抄。
檢查工具多讀了別的檔案或引用別支工具時，那裡的清單要一起加。

在本機試下載（桌寵和製作包都是）：`scripts\package.ps1` 打包後，在 `dist\pets` 跑 `python -m http.server`，`YOUBAN_DESKTOP_PET_PETS_URL` 指過去（例 `http://127.0.0.1:8000`），再從解開的 zip 啟動。

設定 →「一般」的「檢查更新」不等每天的定時，馬上查（自動更新關著也能按）；進度由核心寫在 `%LOCALAPPDATA%\youban-desktop-pet\update\status.json`。
從 `target\` 底下跑的開發版不會自動更新，按「檢查更新」會說「開發中的版本不會更新」。

## 測試

```
cargo test                                         # 規則與邏輯（排程、假日、桌寵包、行為、模組）
node crates/petsettings/ui-tests/settings.test.mjs # 設定畫面（無頭瀏覽器；沒裝 Playwright 就跑 scripts\ui-test.ps1）
node crates/petsettings/ui-tests/shoot.mjs <out.png> --page snip --theme both  # 設定畫面截圖，選項寫在檔頭
target\debug\Youban.exe --soak 600                # 記憶體曲線要平
```

調了動作的幅度或時間（`crates/petsim/src/motion.rs`），桌寵包規範 1.3 的表要跟著更新，不然 `cargo test` 不會過。
Git Bash 跑 `YOUBAN_DESKTOP_PET_UPDATE_SPEC=1 cargo test -p petsim the_spec_lists` 會自動改好，看過 diff 再 commit。

## 排版

Rust 程式用 `cargo fmt` 的預設排版（沒有 `rustfmt.toml`），commit 前跑一次。沒有自動檢查：放進發版流程的話，沒排好會讓推出去的版號發不出來。
全專案重新排版的 commit 列在 `.git-blame-ignore-revs`，GitHub 的 blame 會自動跳過；本機要跳過的話設一次 `git config blame.ignoreRevsFile .git-blame-ignore-revs`。
