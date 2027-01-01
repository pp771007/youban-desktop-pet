# 柚伴（Youban Desktop Pet）給 Claude 的規則

產品名稱在 `petkit::APP_NAME`。資料夾是 `%APPDATA%\youban-desktop-pet`、`%LOCALAPPDATA%\youban-desktop-pet`；改名前的舊資料夾在啟動時自動搬過來（`petkit::paths::migrate_legacy_dirs`，要在寫任何檔案之前呼叫）。執行檔是 `Youban.exe`、`YoubanSettings.exe`（crate 名稱還是 `petcore`、`petsettings`，執行檔名由 `[[bin]]` 指定，要跟 `petkit::paths::CORE_EXE` / `SETTINGS_EXE` 一致）；視窗類別、開機啟動的登錄值、環境變數都用 `YoubanDesktopPet` / `YOUBAN_DESKTOP_PET_` 開頭。

`README.md` 只寫給玩家看（怎麼裝、怎麼玩、常見問題），不放程式資訊。指令、資料夾結構、測試跑法、發版在 `docs/DEVELOPMENT.md`；架構與取捨在 `docs/PLAN.md`；畫面規範在 `docs/design-system.md`。這裡只放「讀程式看不出來、做錯了才會發現」的事。

## 這份檔是公開的 —— 這些不能寫進來

repo 公開在 GitHub 上，這份檔、其他文件、程式註解、commit 訊息都一樣。下面這些要寫就寫進 Claude 的本機記憶，不要進 repo：

- 本機路徑、使用者名稱、電腦名稱
- 工作單位的名稱、內網的主機名稱或 IP
- 帳號、權杖、金鑰（commit 過一次就要當成外洩，直接換掉）
- 只存在這台電腦的東西（本機分支、本機資料夾、暫存區）
- 討論過程：誰提了什麼、什麼被否決、誰嫌什麼醜 —— 只寫最後的決定

寫完要推之前，連 commit 訊息一起掃一遍上面這幾類。

## 產品方向

- **不做養成／解鎖機制**（等級、點數、要累積才能用的動作或台詞）。陪伴只做紀念（「陪伴天數」），不鎖任何東西；新動作、新台詞一律一開始就有。
- **桌寵講的話、桌寵跳出的框都用牠的口氣**：第一人稱「我」，句尾用「～」「囉」「喔」「耶」，像在跟使用者撒嬌，不寫「已完成…」「已把…」這種系統公告句（例：「幫你把 3 個視窗搬回原位囉～」，不是「已把 3 個視窗放回原位」）。數量是 0 時另外寫一句，不念「0 個」。出錯也用牠的口氣，但一樣要講接下來怎麼辦（「有 2 個太重搬不動，要用系統管理員身分開柚伴才行」）。平常的台詞在 `chatter.rs`，寫新句子前先讀一遍對齊語氣。桌寵包自己的 `chat` 是那隻的個性，語氣和自稱照牠的，不套這條。設定程式的按鈕、提示維持一般說明口吻。
- 圖用 AI 出（提示詞：桌寵在 `docs/pet-art-prompts.md`，其他在 `docs/art-prompts.md`；風格 B 平塗）。會放在桌寵旁邊的東西（點心、球、頭上的表情符號）要用同畫風的圖——程式畫的向量小插圖跟桌寵擺在一起會很突兀；功能小圖示（設定、頭上的框）是自己畫的一套，規則見 `design-system.md` 第 2 節。

## 設定頁照「在調什麼」分段

功能頁的設定照性質分成幾段（`app.js` 的 `subSection`，例：截圖頁「快捷鍵」「截進去的東西」「存檔」），段落標題同時列在側邊欄那一頁底下當子分類，點了捲過去。新增設定項時放進講同一件事的那一段，沒有合適的就開新的一段；不要開「其他」這種段，也不要做預設收起來的區塊 —— 收起來的設定沒人找得到。會越存越多的清單（記住的視窗、傳話紀錄）自己一段，設定段排在它後面也找得到（側邊欄點得到）。

## 機密資料存認證管理員

授權碼、權杖這類別人拿到就能用的東西，存進 Windows 認證管理員（`petkit::secrets`），不放 `config.json`：設定檔是一般文字檔，玩家會整份複製、貼給別人看。設定程式寫、核心讀；畫面上只露末幾碼。

## 使用者按了什麼，框要標成回應

功能回應使用者操作的框（選單、設定裡按的）丟出時加 `.reply()`（`modules::CardPost`）：插隊馬上顯示、換掉這個功能上一次的回應。忘了加不會出錯，只會在後面排隊、跟上一次的疊在一起。排程、系統自己發生的不要加。

## 重開柚伴之後還在不在

柚伴會自己重開（自動更新），使用者也會手動關掉再開。新增「會跨時間」的狀態（等待中、今天做過、累計多久）時先想：重開之後該不該還在？

- 要按完成的框（`Card::needs_done`）由核心統一存在 `state.json`，重開時交回給丟出它的功能決定要不要再跳（`Module::restore_card`，刻意沒有預設實作）。
- 核心自己的狀態放 `app.rs` 的 `RuntimeState`、講話的放 `chatter.rs` 的 `ChatterSaved`；功能模組其他的狀態各自存檔。
- 每補一項就加一條「關掉再開」的測試。

## 改完怎麼驗

- **commit 前跑 `cargo fmt`**：沒有自動檢查，漏了不會有人發現（原因見 `docs/DEVELOPMENT.md` 的「排版」）。
- **改了 `crates/petsettings/ui/` 一定要重新 `cargo build -p petsettings`**：Tauri 把前端打包進執行檔，只改檔案的話實機看到的還是舊版。換了 `crates/petsettings/icons/icon.ico` 則要先 `cargo clean -p petsettings`，不然執行檔圖示不會更新。
- 程式圖示（柚子）的原圖去背後放在四處：`docs/media/logo.png`（README）、`crates/petsettings/icons/icon.ico`、`crates/petcore/assets/app.ico`（`app.rc` 編進 Youban.exe）、`crates/petsettings/ui/logo.png`（設定側邊欄左下角，64px）。托盤圖示另外用目前這隻桌寵的站姿圖。
- **關掉、編、開開發版一律用 `scripts\dev.ps1 restart`**（用法見 `docs/DEVELOPMENT.md` 的「執行」）：它用檔案總管開，柚伴才不會帶著工具的環境變數；核心與設定程式一起編。自己實測加 `-Isolated`：資料在 `.scratch\pet-home`、當作使用者一直在，不用去改使用者的 `config.json`，也不用怕桌寵睡著不講話。
- 看畫面不用動到使用者的螢幕：`Youban.exe --snapshot`（各狀態＋頭上特效）、`--snapshot-cards`（確認框、提示框、講話泡泡、點心與球）、`--shot <out.png>`（執行中的柚伴現在畫面上的樣子）；設定畫面用 `crates/petsettings/ui-tests/shoot.mjs`（改了按鈕加 `--el <選擇器> --states --theme both`）。
- **動作要給影片看，不要給逐格拼圖**：單一動作用 `sh scripts/frames-video.sh -a <動作>`；執行中的柚伴（過場、泡泡、框、點心與球）用 `sh scripts/record-video.sh -t <秒> '<要 --send 的 JSON>'`，不要錄螢幕。
- 實機端對端：`Youban.exe --send '{"cmd":"..."}'` 送測試指令（`say`、`toy`、`drop`…，名稱在 `petkit::ipc`），`Youban.exe --status` 直接印出狀態，`dev.ps1 wait-log <文字>` 等 log。`--send` 從 Bash 下；Windows PowerShell 5.1 會吃掉 JSON 的雙引號。需要一個能移動又不搶焦點的測試視窗：PowerShell 開 WinForms，`ShowWindow(h, 4)`＋`SetWindowPos(..., SWP_NOACTIVATE)`。
- 驗證時用了臨時湊的做法（手動查座標、錄螢幕、一串拼起來的指令），而且下次還會用到 → 問使用者要不要做成 `Youban.exe` 的命令列選項或 `scripts/` 的腳本，講清楚現在的做法哪裡麻煩、做成工具大概多大。

## 安裝程式

- `installer/youban.iss` 與 `ChineseTraditional.isl` 要存成 **UTF-8 with BOM**，不然 Inno Setup 讀中文會變亂碼。左側大圖、右上小圖（`wizard-*.bmp`、`small-*.bmp`）每種螢幕縮放各一張，換圖時整組重做。
- 本機要做安裝程式：Inno Setup 免安裝解到暫存資料夾、`$env:ISCC` 指過去（見 `docs/DEVELOPMENT.md`），用完刪掉。實測安裝畫面不用搶使用者的滑鼠：找 `TWizardForm` 視窗裡 class 是 `TNewButton` 的按鈕，對它 `PostMessage` 空白鍵按下／放開（`BM_CLICK` 在視窗不在前景時會失效），每頁用 `PrintWindow` 截圖；解除安裝用 `unins000.exe /VERYSILENT /SUPPRESSMSGBOXES`。
- **改了更新或安裝程式，兩種版本都要實際更新一次**：做兩個版號的包，`python -m http.server` 放一份假的 `latest.json`（格式照 GitHub 的 `releases/latest`），`YOUBAN_DESKTOP_PET_UPDATE_URL` 指過去再啟動，刪掉 `%LOCALAPPDATA%\youban-desktop-pet\update\last-check` 讓它馬上查。打開一分鐘內下載好就會自己換上（log 依序出現 `staged`、`applying update in a quiet moment`、`update applied`）；超過一分鐘才下載好，就送 `applyUpdate` 指令換上。從 Git Bash 叫 `scripts\package.ps1` 會抓到 Git 附的 `tar` 而失敗，要從 PowerShell 跑。安裝版要看三件事：「應用程式」清單的版本號有跟著變；資料夾裡只有 `unins000`，出現 `unins001` 就是 AppId 變了，被當成另一個程式；開機啟動沒被打開。安裝版背景更新的安裝紀錄在 `%LOCALAPPDATA%\youban-desktop-pet\update\setup.log`，更新後柚伴沒回來就先看它。

## 圖片素材

- `crates/petcore/assets/` 的圖用 `include_bytes!` 編進執行檔，不用另外打包。
- 交來的桌寵圖是處理好的成品：直接換進 `pets/<桌寵>/frames/`，照 `docs/pet-pack-spec.md` 的「交件前逐項看」檢查過、確定不再改才 commit，不用另外存原稿。只有「一定要」那幾項沒過才請對方重畫，「建議」的提一句就好，不要列成要改的清單。
- **還在改的圖不要 commit，定稿了再一次放進去**（桌寵圖、`art/` 的圖都一樣）：換掉或刪掉的舊圖會永遠留在 Git 歷史裡，佔的空間收不回來，能放的桌寵就變少。中間版本留在 repo 外面。已經在歷史裡的舊圖不清（要改寫整段歷史、強制推送），儲存庫接近 GitHub 建議的 1GB 再評估。
- 使用者給的圖常是洋紅底的多格拼圖（JPEG）：切格後**從格子邊緣往內填色**當背景（圖案都有深色外框包住，裡面的白色高光不會被誤刪），被圈住的飽和洋紅另外清掉，邊緣用「背景色 → 外框色」的混合比例還原透明度，不然會留粉紅邊。縮到長邊 128～160px 存 PNG。

## Git

- GitHub 上是**公開** repo（私人 repo 的 Release 下載要權杖，自動更新用不了）；什麼不能寫見最上面那節。
- **commit 完直接 push `main`，不用先問**；推之前照最上面那節掃一遍。要先確認的只有發版（推 tag、發 Release），見下面兩條。
- 發版照 `docs/DEVELOPMENT.md` 的「發版」：改版號、本機打帶玩家說明的 annotated tag → 先只推 main，等 `ci.yml` 綠 → 才推 tag → GitHub Actions 打包、發 Release。不用在本機跑測試。已發布的 tag 不要再動。
- **推 tag 之前先把版號、玩家看的更新說明全文、會影響誰講給使用者聽，等他同意**。`.claude/hooks/release-guard.mjs` 會擋推 tag、`gh release create` 這類指令，擋下時的訊息會說怎麼放行。缺口：它只在「這個 repo 開的 session」裡生效，從別的資料夾開的 session 進來操作不會被擋；用變數拼出來的指令也認不出來。
