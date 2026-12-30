# 用 ChatGPT 出圖的提示詞

規範本體：桌寵 → `pet-pack-spec.md`；UI → `design-system.md`。這份是照規範寫好、可以直接貼的提示詞。
第一隻桌寵：**Q 版水豚**。

## 流程

| 步 | 出什麼 | 用途 |
|---|---|---|
| 0 | 風格探索：同一隻水豚 4 種畫風 | 你挑一種，之後全家族（桌寵＋UI）都照它 |
| 1 | 角色設定稿 | 之後每一張都附上它，維持長相一致 |
| 2 | 動作圖 | 桌寵本身 |
| 3 | UI 風格稿 | 我照著用程式實作，不直接放進程式 |
| 4 | App 圖示 | 主視覺，我轉成多尺寸 |
| 5 | 空狀態插圖 | 清單沒東西時的畫面 |

- **桌寵開一個對話、UI 開另一個對話**，每個對話只做一件事，AI 比較記得住
- 從第 1 步起，每次都**附上前面定稿的圖**當參考
- 歪掉的單張重出，不用全部重來

## 透明背景先驗證

所有圖都要真正的透明背景。**第 0 步的風格探索圖出來後先傳給我**，我驗它是不是真的有透明通道：

- 是 → 照這份繼續
- 不是（畫出灰白棋盤格、或白底）→ 我改提示詞或換做法，不要硬做下去

自己大概看一下的方法：下載的 PNG 放到深色背景上看（例如 Telegram 深色模式傳給自己），
四周還看得到灰白格子 = 那是畫出來的假透明。

---

## 第 0 步：風格探索

```
我要做一個 Windows 桌面寵物 app，主角是一隻 Q 版水豚。先做風格探索。

角色：圓滾滾的 Q 版水豚，暖棕色短毛，小圓耳朵，豆豆眼，一臉悠哉，頭上頂著一顆小橘子。2～3 頭身，正面偏 3/4 站姿。

請把同一隻角色用 4 種不同的畫風各畫一次，排成 2×2 四格，每格標一個代號（A、B、C、D）：
A. 柔和厚塗插畫風：細膩的明暗與毛流，溫暖光線
B. 精緻平塗貼圖風：乾淨俐落的輪廓線，賽璐璐兩階陰影
C. 3D 軟膠公仔質感：像高品質收藏公仔的渲染，柔和的次表面散射
D. 細緻像素風：高解析度像素藝術，邊緣乾淨

品質要求：商業產品等級，細節乾淨、比例精準、光源統一從左上方來。
縮小到 128 像素時仍要一眼認得出輪廓與表情。
背景：真正的透明背景 PNG（帶 alpha 通道）。不要白底、不要灰白棋盤格、不要地面陰影、不要格線或邊框，
四隻之間用留白分開，代號字母放在每隻的正下方。
```

---

## 第 1 步：角色設定稿

把 `{選定的風格}` 換成第 0 步挑中的那一段描述（例如「B. 精緻平塗貼圖風：乾淨俐落的輪廓線，賽璐璐兩階陰影」），並附上第 0 步的圖：

```
請以附圖中 {代號} 的畫風，為這隻 Q 版水豚畫正式的角色設定稿。

角色：圓滾滾的 Q 版水豚，暖棕色短毛，小圓耳朵，豆豆眼，一臉悠哉，頭上頂著一顆小橘子。2～3 頭身。
畫風：{選定的風格}

內容：同一隻角色的正面、3/4 側面、正側面（面向右）三個角度，並排站在同一條水平線上，大小一致。

品質要求：商業產品等級，細節乾淨、比例精準、光源統一從左上方來；縮小到 128 像素仍要認得出來。
背景：真正的透明背景 PNG（帶 alpha 通道）。不要白底、不要灰白棋盤格、不要地面陰影。
角色外圍不要光暈、外發光、邊緣補光。
不要文字、不要邊框、不要其他物件。
```

---

## 第 2 步：動作圖（一張圖 4 個姿勢）

ChatGPT 出圖次數有限，所以**一張圖畫 4 個姿勢，排成 2×2**（風格探索那張已經驗證過：4 隻一起出、透明背景照樣成功）。
程式這邊用 `Youban.exe --slice` 自動找出每一隻、裁好、依「左上 → 右上 → 左下 → 右下」命名，不用手動切：

```
Youban.exe --slice <多格圖.png> capybara walk_01 walk_02 walk_03 walk_04
```

開新對話、附上 `art/<桌寵>/reference.png`，「共用規範」**只貼一次**，之後每次貼一組。
四格裡有一隻歪掉：跟 ChatGPT 說「只重畫第 X 格」，不用整張重來。

### 共用規範

```
附圖是我的桌面寵物角色設定稿。接下來我每次請你畫一組動作，一張圖裡畫 4 個姿勢（排成 2×2），整個對話都照這些規則：

- 四格都是附圖這隻角色：比例、配色、毛色、頭上的小橘子、輪廓線粗細、畫風、光源方向完全一樣
- 四格裡頭和眼睛的大小一致（身體壓扁、伸展時，整隻的高度可以不一樣）、腳底（或貼地的身體）在各自格子裡的同一個高度
- 臉或身體偏一邊的姿勢一律朝右（左右搖晃的除外）；躺著、趴著的頭在右邊
- 離鏡頭遠的那隻手腳只比近的暗一點、同一個顏色，不要變成紫色或灰色；近的手、袖子、衣服每一格都一樣亮
- 格與格之間留大片空白分開（至少半個角色寬），不要畫格線、邊框、編號、文字
- 排列順序：左上 → 右上 → 左下 → 右下
- 真正的透明背景 PNG（帶 alpha 通道），不要白底、不要灰白棋盤格、不要地面陰影
- 角色外圍不要光暈、外發光
- 品質：商業產品等級，細節乾淨
```

### 八組（照平常最常看到的排優先）

| 組 | 四格（左上 → 右上 → 左下 → 右下） | 切圖名稱 |
|---|---|---|
| 1 走路 | 四格都是正側面、面向右、慢悠悠地走：① 右前腳與左後腳往前踏 ② 四腳靠攏、身體在最高點 ③ 左前腳與右後腳往前踏 ④ 四腳靠攏、身體在最高點（腳的前後與 ② 相反） | `walk_01` `walk_02` `walk_03` `walk_04` |
| 2 睡覺＋提醒 | ① 趴著睡，頭在右邊、四腳收在身體下、眼睛閉著 ② 同一個睡姿、吸氣身體微微鼓起 ③ 正面站立、前腳舉起金色小鈴鐺搖動、表情認真 ④ 同 ③、鈴鐺擺到另一邊、嘴巴張開像在喊 | `sleep_01` `sleep_02` `notify_01` `notify_02` |
| 3 拎起來＋掉落 | ① 被人從背上拎起來懸空、四腳自然下垂、一臉無所謂 ② 同樣懸空、四腳在空中划動、有點困惑 ③ 從空中往下掉、四腳張開、小橘子微微飄起、驚訝，身體照站姿的比例、不要拉長 ④ 剛落地、身體壓扁一點、四腳彎曲緩衝 | `drag_01` `drag_02` `fall_01` `land_01` |
| 4 心情 | ① 正面、前腳舉起、眼睛笑成彎月、臉頰泛紅 ② 正面、開心地跳起離地、小橘子跟著彈起 ③ 像人一樣坐著、屁股著地、前腳放肚子上 ④ 跟設定稿正面完全相同的站姿、只有眼睛閉起來 | `happy_01` `happy_02` `sit_01` `blink_01` |
| 5 小動作 | ① 站著、頭轉向側邊張望 ② 站著打瞌睡、頭往前垂、眼睛閉著 ③ 站著打大哈欠、眼睛瞇成一線 ④ 前腳往前伸、屁股翹高伸懶腰 | `look_01` `doze_01` `yawn_01` `wake_01` |
| 6 爬牆＋說話 | ① 側面身體直立、四腳抓著右邊的牆往上爬（牆不用畫）、面向右 ② 同 ①、換另一組腳往上 ③ 正面站立、一隻前腳比向旁邊像在解說、嘴巴閉著 ④ 同 ③、嘴巴張開在說話 | `climb_01` `climb_02` `talk_01` `talk_02` |
| 7 小跳＋頭暈 | ① 蹲低準備起跳、頭跟站姿一樣大所以整隻比較矮、眼睛瞇成 > < ② 跳在半空、抬頭往右上看、兩隻前腳往上伸出去、身體往右上方伸展、開心張嘴 ③ 正面站著頭暈：螺旋眼、頭和身體往左歪、搖搖晃晃 ④ 同 ③、往右歪 | `hop_01` `hop_02` `dizzy_01` `dizzy_02` |
| 8 吃點心 | ① 跟設定稿正面完全相同的站姿、頭的位置不動、兩眼滿足地閉著、嘴巴閉著在嚼 ② 同 ①、嘴巴微微張開嚼到一半 ③④ 再畫一次 ①② 當備選。不要畫食物，點心程式會畫 | `eat_01` `eat_02` `-` `-`（`-` 那格不切；備選比較好就把名稱對調） |

貼法：共用規範之後，每次貼「第 N 組：」加上那一列的四格描述。

**走路的後腳換邊 AI 畫不出來**：不管寫多細，後半步都會畫成跟前半步同一隻腳往後伸，叫它拿前半步改圖也一樣，還會把畫風改掉。
做法是只出前半步 4 張，後半步的跨步格用前半步那張改色：把往後伸的遠側深色腳改成近側的淺色腳（腳掌留深色），其他 3 張前後共用。
改色只能用在腳：看不出哪隻在前面才混得過去。手臂在身體前面還是後面一眼就看得出來，換手（人形走路的擺手、爬牆）要重畫。

**想要更順的動作**：先出好關鍵姿勢，再用這段補中間（一樣可以一次要 4 張過渡）：

```
附圖是同一隻角色同一個動作的第 {N} 張與第 {N+1} 張。請畫出這兩張正中間的過渡姿勢，
其他條件（角色、大小、位置、透明背景）完全照共用規範。
```

### 牠自己的生活：吃便當、追蝴蝶／蜻蜓／蜜蜂

使用者不用理牠、牠自己會做的事。**只出道具圖、六隻桌寵通用**，桌寵不用另外畫：
跟點心和球一樣，吃便當用現有的吃東西動作，追蟲用現有的走路、跳；蟲在空中亂飛由程式移動。

一張圖 8 格，切圖名稱（左上 → 右上 → 左下 → 右下）：
`butterfly_01` `dragonfly_01` `bee_01` `bento_01` `butterfly_02` `dragonfly_02` `bee_02` `bento_02`。
蟲的上下兩格輪流播就是拍翅膀；便當是吃之前（滿的）與吃完（空的）。

附上 `art/capybara/reference.png`（只拿來對齊畫風），貼這段：

```
Using the same art style as the attached character (thick dark-brown outline, flat two-tone cel shading, no glow), draw eight small prop sprites for a desktop-pet app, arranged in a grid of 4 columns x 2 rows, each centered in its own cell with a wide empty gap around it. Do NOT draw the character itself — only the props. Each column is one prop; the top and bottom cells are its two frames.

Top row:
1. Butterfly - wings open: seen from slightly above, both wings spread wide; soft pale-yellow wings with orange edges and two small dark-brown spots, small dark-brown body and two curled antennae.
2. Dragonfly - wings up: side view facing RIGHT, slender teal-blue body, big round eyes, two pairs of clear pale-blue wings with a dark-brown outline, wings raised.
3. Bee - wings up: side view facing RIGHT, round fluffy body with yellow and dark-brown stripes, tiny stinger, big friendly eyes, two small rounded pale-blue wings raised.
4. Lunch box - full: a small rectangular Japanese-style bento box seen from the front and slightly above, red lacquer outside, no lid, filled with white rice, one yellow rolled omelet slice, one small broccoli floret and one little red sausage.

Bottom row:
5. Butterfly - wings closed: the same butterfly in side view facing RIGHT, wings pressed together pointing straight up above the body.
6. Dragonfly - wings down: identical to 2 except the wings are lowered.
7. Bee - wings down: identical to 3 except the wings are lowered.
8. Lunch box - empty: the same box from the same angle, now empty except for a few grains of rice.

The two frames of each prop are the same size and the same position in their cells, so they can alternate smoothly. Each prop fills most of its cell. Keep shapes simple and chunky so the insects still read when shown about 32 pixels wide and the lunch box about 48 pixels wide.
No character, no text, no labels, no frames or circles behind them, no motion lines, no chopsticks.
Background: one solid flat magenta color #FF00FF filling the whole image — no gradient, no texture, no shadow, no checkerboard. Do not use magenta or hot pink anywhere inside the props.
```

背景用洋紅：Gemini 這類給不出真正透明的，洋紅跟這幾樣道具的顏色都撞不到，去背照 `CLAUDE.md`「圖片素材」那條洋紅底的做法。

### 天氣特效：小雲、雨滴、雪花、太陽

正在下雨、打雷、下雪、很熱時，桌寵頭上偶爾飄一朵小雲下一陣雨（或飄雪、冒太陽）。**只出道具圖、六隻桌寵通用**；
雨滴、雪花往下掉、太陽轉動都由程式動。

一張圖 8 格，切圖名稱（左上 → 右上 → 左下 → 右下）：
`cloud_rain` `cloud_storm` `sun` （第 4 格不用）`raindrop` `splash` `snowflake_01` `snowflake_02`。
雪花兩種形狀混著掉，看起來比較自然。太陽的第二格 Gemini 畫成跟第一格一模一樣，所以只用一張，閃動由程式縮放。

附上 `art/capybara/reference.png` 與 `art/props/sheets/life.jpg`（只拿來對齊畫風），貼這段：

```
Using the same art style as the attached images (thick dark-brown outline, flat two-tone cel shading, no glow), draw eight small weather prop sprites for a desktop-pet app, arranged in a grid of 4 columns x 2 rows, each centered in its own cell with a wide empty gap around it. Do NOT draw any character — only the props.

Top row:
1. Rain cloud: a small puffy cloud seen from the front, soft blue-grey with a lighter top, flat bottom edge, three or four round bumps on top. No raindrops attached.
2. Storm cloud: the same cloud shape and size but darker slate-grey, with one small chunky yellow lightning bolt sticking out from the bottom.
3. Sun - frame 1: a round warm-yellow sun with a slightly orange rim and eight short rounded triangular rays.
4. Sun - frame 2: identical to 3 except the rays are rotated by half a step (22.5 degrees), so the two frames alternate as a twinkle.

Bottom row:
5. Raindrop: a single light-blue water drop, pointed top and round bottom, small white highlight on the upper left.
6. Splash: a tiny light-blue splash where a drop hits the ground — a small flat puddle with three little droplets jumping up.
7. Snowflake - shape A: a simple six-armed white snowflake with very light pale-blue shading, chunky arms.
8. Snowflake - shape B: a different simple six-armed white snowflake (small branches at the arm tips), same size as 7.

Each prop fills most of its cell. Keep shapes simple and chunky so they still read when shown small: the clouds about 64 pixels wide, the sun about 40 pixels, the raindrop, splash and snowflakes about 16 pixels.
No character, no faces on the props, no text, no labels, no frames or circles behind them, no motion lines.
Background: one solid flat magenta color #FF00FF filling the whole image — no gradient, no texture, no shadow, no checkerboard. Do not use magenta or hot pink anywhere inside the props.
```

### 撐傘、鑽紙箱

下雨時桌寵頭上撐一把傘；偶爾冒出一個紙箱，牠跳進去只露出頭。**只出道具圖、六隻桌寵通用**：
傘畫在桌寵後面（傘柄藏在頭後）；紙箱畫在桌寵前面，桌寵往下沉，身體被箱子擋住，所以箱子只要正面、不要後面那片蓋子。

一張圖 2 格，切圖名稱（左 → 右）：`umbrella` `box`。

附上 `art/capybara/reference.png` 與 `art/props/sheets/weather.jpg`（只拿來對齊畫風），貼這段：

```
Using the same art style as the attached images (thick dark-brown outline, flat two-tone cel shading, no glow), draw two prop sprites for a desktop-pet app, side by side in 2 columns x 1 row, each centered in its own cell with a wide empty gap around it. Do NOT draw any character — only the props.

1. Umbrella: an open umbrella seen from the front and slightly below. The canopy is a wide, gentle dome made of 6 panels alternating warm yellow and cream, with a small round tip on top and softly scalloped edges. A straight dark-brown handle goes straight down from the center of the canopy and ends in a J-shaped hook. The canopy is about three times as wide as it is tall; the handle is about as long as the canopy is wide.
2. Cardboard box: an open, empty cardboard box seen from the front and slightly above, light brown with a darker brown strip of tape down the middle of the front panel. Only the left and right top flaps are open, folded outward and slanting down to the sides; there is NO back flap and NO front flap. The opening shows a dark brown inside. The box is a little wider than it is tall.

Each prop fills most of its cell. Keep shapes simple and chunky so they still read when shown about 80 pixels wide.
No character, no text, no labels, no frames or circles behind them, no motion lines, no shadow on the ground.
Background: one solid flat magenta color #FF00FF filling the whole image — no gradient, no texture, no shadow, no checkerboard. Do not use magenta or hot pink anywhere inside the props.
```

### 拿到圖之後（進桌寵包之前）

**處理好的成品**（一張一格、透明底、顏色和外框跟這隻的舊圖一致）直接換進 `pets/<桌寵>/frames/`，只做最後一步的檢查。

還沒處理過的圖才要全部走一遍：AI 每一批的顏色都不一樣，畫得越小、描邊相對越粗，要先調過才放得進同一隻桌寵。
工具在 `scripts/art/`，都直接覆蓋圖檔；要先裝 Pillow（`pip install pillow`；`framescale.py` 另外要 `numpy`），每支開頭都有用法說明。

1. 有畫藍色牆線的（爬牆那種）先用 `unguide.py` 去掉，再用 `Youban.exe --slice` 切進 `pets/<桌寵>/frames/`。
   切出來的隻數跟名稱數對不上，是兩隻靠太近被當成同一隻，要手動裁開。
2. **調色**：`colormatch.py apply <舊圖一張> <這批一張> <這批全部>`。兩張基準挑姿勢相近的（例如都是正面站），看調完的鼻子顏色有沒有跟舊圖接近，接近就是對的。**一批只能跑一次**。
3. **削外框**：先用 `outline.py` 量舊圖，算出「外框佔身高 % × 那個狀態的 heightRatio」當目標（水豚約 2.1），
   再對每組動作跑一次 `thinline.py <目標> <heightRatio> <那組的全部圖>`（同一組要一起跑，張與張之間才一致）。
4. **逐張檢查**：`compare.py <輸出.png> --zoom 3 --rev <換圖之前的 commit> <圖…>` 新舊並排，看細線（橘子、葉子、耳朵）還在、深色腳掌沒被切掉。
   顏色判斷是照水豚的配色調的（深咖啡外框、灰褐腳掌、綠葉子），換一隻配色不同的桌寵要先抽幾張檢查。
5. **同一組的每張，頭畫得一樣大**（規則見 `pet-pack-spec.md` 的「`heightRatio` 怎麼算」）：AI 分開畫的幾張常常大小不一（水豚走路差到 8%），程式整組用同一個比例播，畫小的那張就像身體縮一下。
   `framescale.py --overlay <疊圖.png> <那組的全部圖>` 量每張的大小；比的是頭這種不會動的部位（`--box` 指定），不要比整隻（腳和尾巴一動就量歪）。
   差 8% 以上、而且疊圖確認對得上才加 `--apply`；差幾 % 是畫法本身的誤差。左右歪頭的動作（頭暈）疊不起來，這招量不了。
6. 照 `pet-pack-spec.md` 的「交件前逐項看」檢查一遍，排列圖上順便看每張的顏色一不一致，再 commit。

---

## 第 3 步：UI 風格稿

開新對話，附上角色設定稿。這些是**給我照著實作的參考**，畫面上的文字可以是示意。
每張都先貼這段共用前言：

```
我在做一個 Windows 桌面寵物 app，主角是附圖這隻 Q 版水豚。請設計 app 的介面，畫風和附圖角色同一個世界觀。

品質要求：商業產品等級，像頂尖設計獎得獎 app 的精緻度；
間距一致、圓角一致、陰影柔和有層次、配色以角色的暖棕與橘為基調，搭配大量留白。
不要擬物風的厚重質感，不要過多漸層。介面文字用繁體中文。

這一張要畫：
```

| 檔名 | 接在「這一張要畫：」後面 |
|---|---|
| `ui-bubble.png` | Windows 桌面一角，水豚站在工作列上方，頭上冒出一個確認框：大字「喝水時間」、小字「14:00」，下面兩顆按鈕「完成」「稍後」。框有一個尾巴指向水豚。淺色模式 |
| `ui-bubble-dark.png` | 同上，深色模式 |
| `ui-menu.png` | 水豚旁邊的右鍵選單：每一項是圖示加文字——「新增提醒」「換一隻桌寵」「儲存視窗位置」「恢復視窗位置」「設定」「暫停」「結束」，其中一項是滑鼠滑過的樣子 |
| `ui-settings-reminders.png` | 設定視窗的「提醒」頁：左側導覽（提醒、桌寵、視窗歸位、一般，圖示加文字），右邊是提醒列表，每一列最醒目的是「下次響的時間」，有一則是暫停中（淡色） |
| `ui-settings-edit.png` | 編輯一則提醒的畫面：標題、時間、重複方式（每天／每週／每月／工作日）、遇到假日（照常／跳過／順延／提前），下方預覽「接下來五次」的日期，其中一天因為國定假日被跳過、標示出來 |
| `ui-settings-pets.png` | 設定視窗的「桌寵」頁：排成一格一格，每一格是一隻桌寵的圖和名字，目前使用中的那格有明顯的選取標記，最後一格是「加入新桌寵」 |

---

## 第 4 步：App 圖示

```
附圖是我的桌面寵物 app 的主角。請設計 app 圖示：

- 只用水豚的頭部特寫，帶著頭上的小橘子，表情悠哉
- 圓角方形底板，底板用角色的暖色系，簡潔、不要細碎的背景
- 輪廓在縮小到 32 像素時仍要清楚
- 品質：商業產品等級，像應用程式商店上的精品 app 圖示
- 1024×1024，不要文字
```

---

## 第 5 步：空狀態插圖

附上角色設定稿，透明背景，畫風同角色，不要文字。

| 檔名 | 內容 |
|---|---|
| `empty-reminders.png` | 水豚躺在一張空白便條紙旁邊悠哉地睡午覺（提醒列表是空的時候用） |
| `empty-windows.png` | 水豚拿著一個小相框，相框裡是空的（還沒記錄任何視窗時用） |
| `welcome.png` | 水豚揮手打招呼，旁邊有一個小行李箱，像剛搬進你的桌面（第一次啟動時用） |

---

## 第 6 步：表情特效（桌寵頭上冒出來的符號）

附上角色設定稿（或點心與球那張），一張圖出 10 個：

```
請用附圖同一個畫風（精緻平塗貼圖風：乾淨俐落的深咖啡色粗輪廓線、賽璐璐兩階陰影、無外發光），
畫 10 個漫畫式的表情符號貼紙，排成 5 欄 × 2 列，每格一個、置中、彼此用留白分開：

第一列：
1. 紅色愛心（圓潤飽滿，左上一小塊高光）
2. 淺藍色汗滴（上尖下圓）
3. 驚嘆號「!」（橘黃色）
4. 問號「?」（淡紫色）
5. 音符「♪」（橘色）

第二列：
6. 一小團白灰色的灰塵煙霧（落地時揚起的那種，三四個圓團疊在一起）
7. 字母「Z」（睡覺用，淡藍紫色）
8. 四角閃亮星星（金黃色，慶祝用）
9. 生氣的十字青筋符號（紅色，漫畫裡太陽穴上那種）
10. 頭暈的螺旋圈圈（淡紫色）

每個符號都是單獨一個、沒有角色、沒有文字說明、沒有底板或圓框。
縮小到 32 像素時仍要清楚好認。
背景：真正的透明背景 PNG；做不到的話用純洋紅色 #FF00FF 底，我這邊去背。
```

---

## 常見問題

- **背景變成灰白棋盤格** → 回它：「這是畫出來的棋盤格，不是透明。請輸出真正帶 alpha 通道的透明背景 PNG」。還是不行就停，傳給我改做法
- **角色長得跟設定稿不一樣** → 重新附上設定稿，加一句「臉型、毛色、小橘子的位置和附圖一模一樣」
- **同一組動作大小不一** → 引擎整組用同一個比例，不會幫忙拉齊；差 8% 以上用 `framescale.py` 修，或單獨重出那張
