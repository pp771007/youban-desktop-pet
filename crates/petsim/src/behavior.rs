//! 桌寵的行為與物理：純邏輯，不碰 Win32，時間由呼叫端餵進來（可以快轉測試）。
//!
//! 座標一律是螢幕實體像素，`(x, y)` 是腳底中心點。
//! 所有動作都先用「引擎墊底效果」做（只有一張站姿圖也能動）；桌寵包補上同名狀態的圖之後自動改用圖。
//! 桌寵包規範列出的那些動作，幅度與時間在 `motion.rs`。

use petkit::config::Activity;
use petkit::states;

use crate::motion::*;

/// 拖曳要移動超過這麼多（DIP）才算拖，以內算點一下（點心和球也用同一個）。
pub const DRAG_THRESHOLD_DIP: f32 = 4.0;
const GRAVITY_DIP: f32 = 2600.0;
/// 丟出去：放手時的速度上限（DIP/秒）、撞牆後剩下的水平速度、空氣阻力（每秒衰減比例）。
const MAX_THROW_DIP: f32 = 2600.0;
const WALL_BOUNCE: f32 = 0.55;
const AIR_DRAG: f32 = 0.6;
/// 飛行中依水平速度微微翻滾（度／每 DIP/秒）。
const TUMBLE_DEG_PER_SPEED: f32 = 0.012;
/// 腳底離平台（視窗頂端）這麼近就算站在上面。
const PLATFORM_SNAP_PX: f32 = 3.0;
/// 身體跟禁止範圍重疊超過這麼多像素才算碰到（貼著邊站、爬邊時不算）。
const BLOCK_TOUCH_PX: f32 = 0.5;
/// 禁止範圍的頂端當成平台時用的「視窗代碼」：從這裡往下數（真的視窗代碼都是正的）。
const BLOCK_WINDOW_BASE: isize = -1;
/// 撞上看不見的牆之後，那一段牆亮多久。
const BUMP_GLOW_SECS: f64 = 0.6;
/// 站著的視窗一格內移動超過這麼多像素，算「被載著走」（講話系統會想喊一聲）。
const RIDE_NOTICE_PX: f32 = 6.0;
/// 「被載著走」最快多久通知一次。
const RIDE_NOTICE_EVERY_SECS: f64 = 8.0;
/// 走到螢幕邊（或活動範圍的左右邊）時去爬牆的機率（安靜時不爬）。
const CLIMB_CHANCE: f32 = 0.5;
const CLIMB_CHANCE_LIVELY: f32 = 0.8;
/// 在地面走到視窗側邊時沿著它爬上去的機率。
const WINDOW_CLIMB_CHANCE: f32 = 0.3;
const WINDOW_CLIMB_CHANCE_LIVELY: f32 = 0.5;
/// 爬上視窗後走多遠（視窗頂端可走寬度的幾成）。
const WINDOW_TOP_WALK_FRACTION: (f32, f32) = (0.2, 0.6);
/// 爬牆最低爬到離地幾個身高（被滑鼠引去爬時，滑鼠要比這裡高）。
const CLIMB_MIN_RISE_HEIGHTS: f32 = 1.0;
/// 自己去爬牆時爬到離地幾個身高（範圍內隨機，頂端照樣要在螢幕頂往下一個身高以內）。
/// 爬高一點，下來時才有一段沿著牆滑；上限讓大螢幕上不會爬半分鐘。
const CLIMB_RISE_HEIGHTS: (f32, f32) = (3.0, 7.0);
/// 爬到定點就沿著牆滑下來：起步慢慢加速、最快多快（DIP/秒²、DIP/秒），快到底一樣慢慢停，
/// 停在離地這麼多個身高的地方蹬牆跳下來。
const SLIDE_ACCEL_DIP: f32 = 60.0;
const SLIDE_MAX_DIP: f32 = 160.0;
const SLIDE_STOP_HEIGHTS: f32 = 1.0;
/// 從牆上跳下來的初速（DIP/秒）：往外、往上。
const LEAP_OUT_DIP: f32 = 380.0;
const LEAP_UP_DIP: f32 = 420.0;
const DEFAULT_WALK_SPEED_DIP: f32 = 40.0;
const IDLE_SECS: (f32, f32) = (2.5, 6.0);
const IDLE_SECS_LIVELY: (f32, f32) = (1.5, 4.0);
const IDLE_SECS_CALM: (f32, f32) = (4.0, 9.0);
const WALK_SECS: (f32, f32) = (2.0, 6.0);
/// 散步時偶爾小跑步的機率。
const RUN_CHANCE: f32 = 0.15;
const RUN_CHANCE_LIVELY: f32 = 0.3;
/// 走路起步加速、停步減速各花多久。
const WALK_EASE_SECS: f32 = 0.3;
/// 坐下來休息多久（秒，隨機範圍）。
const SIT_SECS: (f32, f32) = (6.0, 14.0);
/// 轉圈圈：花多久、轉幾圈、順便跳多高（以身高計）。
const SPIN_SECS: f32 = 0.9;
const SPIN_TURNS: f32 = 2.0;
const SPIN_HOP: f32 = 0.12;
const SPIN_MIN_WIDTH: f32 = 0.2;
/// 被點時改成轉圈圈（而不是跳一下）的機率。
const SPIN_ON_CLICK_CHANCE: f32 = 0.4;
/// 翻滾：花多久、滾多遠（以身高計）；翻到橫的時候身體抬高一點，不會陷進地面。
const ROLL_SECS: f32 = 1.0;
const ROLL_DIST_HEIGHTS: f32 = 1.3;
const ROLL_LIFT: f32 = 0.25;
/// 追滑鼠：滑鼠高出地面這麼多個身高就搆不到了。
const CHASE_MAX_ABOVE_HEIGHTS: f32 = 3.0;
/// 逗牠：滑鼠在牠身旁（不在身上，在身上晃是摸頭）這麼多個身高以內用力左右晃，
/// `SHAKE_WINDOW_SECS` 內換方向 `TEASE_REVERSALS` 次，牠才跑過來撲。平常工作時滑鼠經過、停在附近、
/// 選字或對準東西時小小來回都不算 —— 牠不會自己跑去滑鼠旁邊干擾人。
const TEASE_NOTICE_HEIGHTS: f32 = 6.0;
const TEASE_REVERSALS: usize = 4;
/// 來回晃：這段時間內換方向夠多次才算（見 `Shake`）。
const SHAKE_WINDOW_SECS: f64 = 1.0;
/// 每一下至少要晃這麼遠（以身高計）。`Shake` 從上次算進去的那一點量，不是從這一下的頭量，
/// 所以晃到兩倍遠才每一下都算得到。
const TEASE_STEP_HEIGHTS: f32 = 0.5;
/// 引誘爬牆：滑鼠貼著螢幕邊或視窗側邊（這麼多個身高以內）晃，牠就跑過去沿著那條邊爬上去。
/// 離多遠注意得到跟逗牠一樣（`TEASE_NOTICE_HEIGHTS`）；貼著邊的地方窄，輕輕晃就算，牆是直的，上下晃也算。
const LURE_EDGE_HEIGHTS: f32 = 0.5;
const LURE_REVERSALS: usize = 3;
/// 每一下至少要晃這麼遠（以身高計），手抖不算。
const LURE_STEP_HEIGHTS: f32 = 0.05;
const CHASE_SECS: f32 = 6.0;
/// 追到離滑鼠這麼近（以身高計）就撲上去。
const POUNCE_RANGE_HEIGHTS: f32 = 0.6;
const POUNCE_SPEED_HEIGHTS: f32 = 1.2;
/// 聞紙條：往前低頭幾度、每秒抽幾下鼻子、每下多低頭幾度、身體壓多少。
const SNIFF_LEAN_DEG: f32 = 7.0;
const SNIFF_HZ: f32 = 3.0;
const SNIFF_BOB_DEG: f32 = 3.0;
const SNIFF_SQUASH: f32 = 0.03;
/// 去拿點心／球：搆得到的距離（以身高計）。
const FETCH_REACH_HEIGHTS: f32 = 0.45;
/// 東西跟牠差這麼多個身高以內算「同一層」（地面或同一個視窗頂）。
const FETCH_SAME_LEVEL_HEIGHTS: f32 = 0.6;
/// 東西落在搆不到的地方：放棄後這段時間不再理它。
const FETCH_IGNORE_SECS: f64 = 20.0;
/// 自己的便當：一整份，吃久一點。
const MEAL_EAT_SECS: f32 = 6.0;
/// 追小蟲：一次最多追多久、撲完喘口氣多久、追不到放棄後多久不追（秒）。
const CRITTER_CHASE_SECS: f32 = 8.0;
const CRITTER_BREATH_SECS: f64 = 2.5;
const CRITTER_GIVE_UP_SECS: f64 = 6.0;
/// 甩：這段時間內被甩這麼多次（放手時快過這個速度，DIP/秒），落地後頭暈。
const DIZZY_THROW_SPEED_DIP: f32 = 1200.0;
const DIZZY_THROWS: usize = 3;
const DIZZY_WINDOW_SECS: f64 = 40.0;
/// 狂甩視窗把站在上面、爬在旁邊的牠甩下來：`SHAKE_WINDOW_SECS` 內換方向這麼多次、每一下至少這麼遠（以身高計）。
/// 平常搬視窗、來回對位置都還抓得住。
const SHAKE_OFF_REVERSALS: usize = 4;
const SHAKE_OFF_STEP_HEIGHTS: f32 = 0.5;
/// 被甩下來時先往上彈多高（以身高計），再往甩的方向飛出去（速度同 `DIZZY_THROW_SPEED_DIP`，剛好算用力甩）。
const SHAKE_OFF_HOP_HEIGHTS: f32 = 1.0;
/// 頭暈中途再冒一次螺旋（螺旋特效本身只播 1.8 秒）。
const DIZZY_RESPIN_SECS: f32 = 1.6;
/// 睡著後，系統閒置時間小於這個就醒來（= 使用者剛碰了滑鼠鍵盤）。
const WAKE_INPUT_SECS: f32 = 1.0;
/// 打瞌睡只在使用者有一陣子沒動電腦時才會出現。
const DOZE_AFTER_IDLE_SECS: f32 = 60.0;
/// 專注這一輪過了幾成之後開始想睡（打哈欠、打瞌睡變多）、睡著。照比例算，25 分鐘、50 分鐘的專注都適用。
const FOCUS_DROWSY_FROM: f32 = 0.4;
const FOCUS_ASLEEP_FROM: f32 = 0.7;
/// 想睡的時候打哈欠、打瞌睡的機會乘幾倍。
const FOCUS_DROWSY_MUL: f32 = 4.0;
/// 專注中被點醒之後，過多久才會再睡回去。
const FOCUS_REWAKE_SECS: f64 = 30.0;
/// 拖曳時鐘擺：水平速度換算成目標角度的係數、彈簧與阻尼。
const DRAG_ANGLE_PER_SPEED: f32 = 0.025;
const DRAG_SPRING: f32 = 60.0;
const DRAG_DAMPING: f32 = 9.0;
/// 拖得比這個快（DIP/秒）就冒汗，最快每隔這麼久冒一次。
const SWEAT_SPEED_DIP: f32 = 1400.0;
const SWEAT_EVERY_SECS: f64 = 0.8;
/// 摸摸頭：滑鼠在桌寵身上這段時間內來回換方向這麼多次。
const PET_REVERSALS: usize = 4;
const PET_WINDOW_SECS: f64 = 1.2;
/// 滑鼠移動小於這個（像素）不算換方向，避免手抖誤判。
const PET_MIN_STEP_PX: f32 = 2.0;
/// 滑鼠在這麼多個桌寵身高以內，桌寵會轉頭看它。
const LOOK_AT_CURSOR_HEIGHTS: f32 = 2.5;
/// 牠自己走動時不走到滑鼠底下：滑鼠在身上會被當成要點牠（`Env::held`），滑鼠不移開就一直站在那裡。
/// 身體邊緣離滑鼠這麼多個身高就停（走路的圖比站姿寬，現有桌寵最多寬 0.47），
/// 滑鼠比腳底高這麼多個身高以內才算擋在前面（走路的圖最高 1.15）。
const CURSOR_GAP_HEIGHTS: f32 = 0.5;
const CURSOR_IN_WAY_HEIGHTS: f32 = 1.25;

/// 走到視窗邊緣、前面有別的視窗頂端（距離都以身寬、高度以身高計）：
/// 縫比 `STEP_OVER_GAP_WIDTHS` 窄（而且兩邊差不多高）直接走過去，身體跨得過去；
/// `LEAP_REACH_WIDTHS` 以內跳過去 —— 對面高出 `LEAP_UP_HEIGHTS` 以內跳到頂上，更高就跳過去抓住側邊爬上去；
/// 再遠但在 `LEAP_LOOK_WIDTHS` 以內，停下來看看；其中只差一點的（`LEAP_TRY_WIDTHS` 以內）偶爾（`LEAP_TRY_FAR_CHANCE`）硬跳，
/// 跳出去差 `LEAP_MISS_HALF_WIDTHS` 搆到對面邊緣、掉下去；
/// 更遠的不理它，照樣走下邊緣掉到底下（這是牠從視窗下來的方式）。
const STEP_OVER_GAP_WIDTHS: f32 = 0.25;
const LEAP_REACH_WIDTHS: f32 = 1.5;
const LEAP_TRY_WIDTHS: f32 = 2.0;
const LEAP_LOOK_WIDTHS: f32 = 3.0;
const LEAP_UP_HEIGHTS: f32 = 0.5;
const LEAP_TRY_FAR_CHANCE: f32 = 0.3;
const LEAP_MISS_HALF_WIDTHS: f32 = 0.4;
/// 跳躍弧線的最高點：比起跳點、落點中比較高的那個再高這麼多（身高）。
const LEAP_APEX_HEIGHTS: f32 = 0.35;
/// 落點離對面邊緣往內多少（半個身寬的幾倍）：整個身體落在上面。
const LEAP_LAND_INSET_HALF_WIDTHS: f32 = 1.0;

const FPS_ACTIVE: u32 = 60;
const FPS_IDLE: u32 = 30;
const FPS_SLEEP: u32 = 15;

/// 待機結束後接下來做什麼（權重）。
const NEXT_WALK: f32 = 45.0;
const NEXT_HOP: f32 = 12.0;
const NEXT_LOOK: f32 = 15.0;
const NEXT_STRETCH: f32 = 10.0;
const NEXT_DOZE: f32 = 8.0;
const NEXT_YAWN: f32 = 6.0;
const NEXT_SIT: f32 = 10.0;
/// 安靜模式不散步，坐下的機會多一點。
const SIT_CALM_MUL: f32 = 2.0;
const NEXT_IDLE: f32 = 10.0;
const NEXT_SPIN: f32 = 5.0;
const NEXT_ROLL: f32 = 6.0;
/// 放音樂時「跟著搖」的權重：跟其他全部加起來差不多，一半左右的時間在搖，中間穿插別的事。
const NEXT_DANCE: f32 = 120.0;
/// 跟著搖：一次搖多久（秒，隨機範圍）、每秒幾拍（一拍擺到一邊）、擺幾度、彈多高（身高的幾成）、多久冒一個音符。
const DANCE_SECS: (f32, f32) = (6.0, 14.0);
const DANCE_BEATS_PER_SEC: f32 = 1.8;
const DANCE_SWAY_DEG: f32 = 10.0;
const DANCE_BOUNCE: f32 = 0.045;
const DANCE_NOTE_EVERY_SECS: f32 = 2.4;
/// 鑽紙箱：跳進、跳出各花多久、跳多高，在箱子裡沉多深（身高的幾成；剛好只露出頭），多久換邊張望一次，
/// 箱子冒出來彈多久。沉的深度跟 `effects::BOX_PER_HEIGHT` 的箱子大小一起調。
const BOX_HOP_SECS: f32 = 0.45;
const BOX_HOP_HEIGHT: f32 = 0.35;
const BOX_SINK: f32 = 0.06;
const BOX_PEEK_SECS: f32 = 1.6;
const BOX_POP_SECS: f32 = 0.25;
/// 分身：整段多久；冒出來、合回來各花多久（中間各自蹦跳）；離本尊多遠、多大、多透明（以桌寵身高計）；
/// 蹦得多高、每秒幾下。分身畫在本尊的視窗裡，離太遠會被視窗邊切掉。
const CLONE_SECS: f32 = 4.5;
const CLONE_POP_SECS: f32 = 0.3;
const CLONE_MERGE_SECS: f32 = 1.0;
/// 合體之後（冒星星）本尊再站多久才回到平常。
const CLONE_REST_SECS: f32 = 0.4;
const CLONE_OFFSET: f32 = 0.78;
const CLONE_SCALE: f32 = 0.85;
const CLONE_ALPHA: f32 = 0.55;
const CLONE_HOP: f32 = 0.12;
const CLONE_HOPS_PER_SEC: f32 = 2.2;
/// 小跳時哼歌、張望時冒問號的機率。
const NOTE_ON_HOP_CHANCE: f32 = 0.4;
const QUESTION_ON_LOOK_CHANCE: f32 = 0.5;

/// 可以站的地方（視窗頂端露出來的那一段）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Platform {
    pub left: f32,
    pub right: f32,
    pub y: f32,
    /// 哪個視窗的頂端（同一個視窗被別的視窗擋住時會切成好幾段，段段同一個值）。
    pub window: isize,
    /// 那個視窗的左邊緣：視窗被拖動時用它算移動了多少（段的左右會因為遮擋改變，視窗左邊緣不會）。
    pub window_left: f32,
    /// 左、右端是視窗真正的側邊時，那條邊從頂端往下露出來到哪個高度（被前面的視窗蓋住的那截不算）；
    /// 桌寵腳邊碰得到這一截才沿著它爬上來。`None` = 不是側邊（被別的視窗、螢幕邊切出來的端點）。
    pub sides: (Option<f32>, Option<f32>),
    /// 視窗底邊。
    pub bottom: f32,
}

/// 視窗的一條爬得上去的側邊。只放在當下用，不留到下一格：視窗會被拖走、蓋住、關掉，
/// 要記的是「哪個視窗的哪一邊」，每一格重新問 `Env::window_side`。
#[derive(Debug, Clone, Copy, PartialEq)]
struct WindowSide {
    window: isize,
    x: f32,
    top: f32,
    /// 從頂端往下露出來到哪個高度（同 `Platform::sides`）。
    reach: f32,
    bottom: f32,
}

impl WindowSide {
    /// 露出來的那截往下伸到腳邊附近（差一個身高以內，跳一下抓得到）；不然是對著空氣或別的視窗爬。
    fn in_reach(&self, feet_y: f32, env: &Env) -> bool {
        self.reach >= feet_y - env.pet_height
    }
}

impl Platform {
    /// 視窗在牠的 `side` 那邊（1 = 右邊，牠貼著視窗的左緣）時爬的那條側邊。
    /// 那一端不是側邊（被蓋住、切在螢幕邊），或旁邊擠不下牠：`None`。
    fn side(&self, side: f32, env: &Env) -> Option<WindowSide> {
        let (x, reach) = if side > 0.0 {
            (self.left, self.sides.0)
        } else {
            (self.right, self.sides.1)
        };
        (env.min_x..=env.max_x).contains(&x).then_some(WindowSide {
            window: self.window,
            x,
            top: self.y,
            reach: reach?,
            bottom: self.bottom,
        })
    }
}

/// 桌面上的點心或球（主程式的物理算好的位置）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ItemView {
    /// 底部中心點。
    pub x: f32,
    pub y: f32,
    pub food: bool,
    /// 落在地上或視窗頂（不在空中）。
    pub grounded: bool,
    /// 桌寵還想去拿（球玩夠了就是 `false`）。
    pub wanted: bool,
    /// 一整份正餐（牠自己的便當）：吃得比點心久。
    pub meal: bool,
}

/// 螢幕上的一個框（實體像素）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

/// 禁止範圍的頂端：可以站、可以走過去（頂端上方留不下一個身高的不算，會被螢幕上緣切掉）。
pub fn block_platforms(blocks: &[Rect], ceiling: f32, pet_height: f32) -> Vec<Platform> {
    blocks
        .iter()
        .enumerate()
        .filter(|(_, b)| b.top - pet_height >= ceiling)
        // 禁止範圍的邊另外處理（走進去就爬過去、會亮紅光），不算視窗的邊。
        .map(|(i, b)| Platform {
            left: b.left,
            right: b.right,
            y: b.top,
            window: BLOCK_WINDOW_BASE - i as isize,
            window_left: b.left,
            sides: (None, None),
            bottom: b.bottom,
        })
        .collect()
}

/// 桌寵正碰著的那段看不見的牆（禁止範圍的邊與頂端、活動範圍的邊）：繪圖層在那裡亮一小段紅光。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Glow {
    /// 橫的一段（腳下、頭頂），`(x, y)` 是那一段的中間。
    Floor { x: f32, y: f32 },
    /// 身旁的那一段（直的），`x` 是牆線、`y` 是那一段的中間。
    Wall { x: f32, y: f32 },
}

impl Glow {
    /// 同一條牆線上（不管亮哪一段）。
    fn same_line(&self, other: &Glow) -> bool {
        match (self, other) {
            (Glow::Floor { y: a, .. }, Glow::Floor { y: b, .. })
            | (Glow::Wall { x: a, .. }, Glow::Wall { x: b, .. }) => (a - b).abs() < 1.0,
            _ => false,
        }
    }
}

/// 每一格由平台層算好的環境。
#[derive(Debug, Clone)]
pub struct Env {
    /// 地面（工作區域底部）。
    pub ground_y: f32,
    /// 腳底中心點能走到的左右範圍。
    pub min_x: f32,
    pub max_x: f32,
    pub px_per_dip: f32,
    /// 整台電腦多久沒有滑鼠鍵盤輸入。
    pub idle_input_secs: f32,
    pub sleep_after_secs: f32,
    /// 走路速度（DIP/秒）；`None` 用預設。
    pub walk_speed_dip: Option<f32>,
    /// 滑鼠位置（螢幕實體像素）。
    pub cursor: Option<(f32, f32)>,
    /// 滑鼠停在桌寵身上或頭上的框上：使用者要點牠（右鍵選單）或點框，待在原地別走開。
    pub held: bool,
    /// 桌寵站姿身高、半個身寬（實體像素）。
    pub pet_height: f32,
    pub pet_half_width: f32,
    /// 視窗頂端（空的 = 不站到視窗上）。
    pub platforms: Vec<Platform>,
    pub activity: Activity,
    /// 不能進去的地方：走進去前會爬上去、從頂端走過去（頂端要另外放進 `platforms`，見 `block_platforms`）。
    pub blocks: Vec<Rect>,
    /// 地面、左右兩面牆、頂端是活動範圍的框（看不見），不是工作列或螢幕邊：碰到時要亮。
    pub invisible_floor: bool,
    pub invisible_walls: (bool, bool),
    pub invisible_ceiling: bool,
    /// 工作區域的左右邊與頂端（爬牆用）。
    pub wall_left: f32,
    pub wall_right: f32,
    pub ceiling: f32,
    pub item: Option<ItemView>,
    /// 飛來身邊的小蟲中心點（還在繞、還沒飛走的才給）。
    pub critter: Option<(f32, f32)>,
    /// 專注中（不含休息）這一輪過了幾成（0～1）：前段陪著、中段想睡、後段睡著。
    pub focus_progress: Option<f32>,
    /// 電腦正在放音樂（喇叭持續有聲音一陣子了）：閒著時常常跟著搖。
    pub music: bool,
}

impl Env {
    /// 視窗 `window` 的側邊現在在哪（`side` 同 `Platform::side`）；視窗不見了或那條邊爬不了就是 `None`。
    fn window_side(&self, window: isize, side: f32) -> Option<WindowSide> {
        self.platforms
            .iter()
            .filter(|p| p.window == window)
            .find_map(|p| p.side(side, self))
    }

    /// 只在 `area` 裡面活動：框的底邊是地板、左右是牆、頂端是天花板，框外的視窗頂不能站。
    pub fn confine_to(&mut self, area: Rect) {
        self.invisible_floor = area.bottom < self.ground_y;
        self.invisible_walls = (area.left > self.wall_left, area.right < self.wall_right);
        self.invisible_ceiling = area.top > self.ceiling;
        self.ground_y = self.ground_y.min(area.bottom);
        self.ceiling = self.ceiling.max(area.top);
        self.wall_left = self.wall_left.max(area.left);
        self.wall_right = self.wall_right.min(area.right);
        self.min_x = self.wall_left + self.pet_half_width;
        self.max_x = (self.wall_right - self.pet_half_width).max(self.min_x);
        let (top, bottom, left, right) = (
            self.ceiling + self.pet_height,
            self.ground_y,
            self.wall_left,
            self.wall_right,
        );
        self.platforms.retain_mut(|p| {
            p.left = p.left.max(left);
            p.right = p.right.min(right);
            p.y >= top && p.y < bottom && p.right > p.left
        });
    }
}

/// 旋轉的軸心。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pivot {
    Feet,
    /// 被拎起來：以頭頂為軸。
    Top,
    /// 翻滾：以身體中心為軸。
    Center,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Input {
    PointerDown {
        x: f32,
        y: f32,
    },
    PointerMove {
        x: f32,
        y: f32,
    },
    PointerUp,
    /// 滑鼠在桌寵身上移動（沒按著）。
    Hover {
        x: f32,
    },
}

/// 落地的煙照這個落差（以身高計）畫成原本的大小；冒紙箱、變分身「噗」一下也用它。
pub const DUST_NORMAL_DROP: f32 = 2.0;

/// 頭上冒出來的表情特效（由繪圖層用向量畫）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Emote {
    Hearts,
    Sweat,
    Alert,
    /// 腳邊噴出一陣煙。`drop`：從多高落下來（以身高計，從落地速度換算，被丟下來的力道也算進去）：越高煙越大。
    Dust {
        drop: f32,
    },
    Note,
    Question,
    /// 紀念日的閃亮星星。
    Star,
    /// 被戳太多次生氣。
    Anger,
    /// 被甩到頭暈。
    Dizzy,
}

/// 發生在桌寵身上、講話系統會想回應的事（由 `drain_happenings` 取走）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Happening {
    /// 被點了一下；`during` = 被點的時候牠在做什麼。
    Clicked { during: ClickedDuring },
    /// 被摸頭摸到開心。
    Petted,
    /// 被甩出去；放手時的速度（DIP/秒）。
    Thrown { speed_dip: f32 },
    /// 被甩暈了（落地之後）。
    Dizzy,
    /// 睡醒了；睡了多久（秒）。
    Woke { slept_secs: f32 },
    /// 站著的視窗被拖動，牠跟著被載走。
    Riding,
    /// 吃完點心。
    Ate,
    /// 踢了球一腳，往 `dir`（-1 左、1 右）。
    Kicked { dir: f32 },
    /// 點心／球搆不到，放棄了。
    GaveUp { food: bool },
    /// 追到飛來的小蟲底下，撲上去（小蟲會閃開）。
    Pounced,
}

/// 被點的時候牠在做什麼（講話系統挑不同的話）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClickedDuring {
    Awake,
    /// 睡覺、打瞌睡、打哈欠。
    Drowsy,
    /// 吃點心吃到一半（被點會停下來，點心還在）。
    Eating,
}

/// 動畫預覽工具可以直接觸發的動作。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Demo {
    Hop,
    Look,
    Stretch,
    Doze,
    Petted,
    Walk { secs: f32 },
    ClimbLeft,
    Sleep,
    Sit,
    Yawn,
    Talk,
    Spin,
    Roll,
    Dizzy,
}

/// 被滑鼠引誘去爬的那條邊。
#[derive(Debug, Clone, Copy, PartialEq)]
enum Lure {
    /// 螢幕邊（`side`：左 -1、右 1），爬到滑鼠的高度 `y`。
    Screen { side: f32, y: f32 },
    /// 視窗 `window` 的側邊：往 `dir` 走過去、沿著它爬上頂端。
    Window { window: isize, dir: f32 },
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Mode {
    Idle {
        until: f64,
    },
    Walk {
        dir: f32,
        until: f64,
        speed_mul: f32,
    },
    Drag,
    Fall {
        vx: f32,
        vy: f32,
    },
    Land,
    Sleep,
    Happy,
    /// 有提醒卡在等使用者處理：站著原地跳。
    Notify,
    Hop,
    Look,
    Stretch,
    Doze,
    Yawn,
    /// 坐下來休息一陣子。
    Sit {
        until: f64,
    },
    Petted,
    /// 爬螢幕邊：`side` -1 = 左邊、1 = 右邊。
    Climb {
        side: f32,
        target_y: f32,
    },
    /// 滑到底（或本來就爬得不高、沒得滑）：往牆壓低身體，`until` 一到就蹬牆跳下來。
    Cling {
        side: f32,
        until: f64,
    },
    /// 爬到定點就沿著牆往下滑到 `stop_y`，接著 `Cling`。
    Slide {
        side: f32,
        stop_y: f32,
    },
    /// 爬禁止範圍或視窗的邊（`side` 同 `Climb`：範圍在牠的哪一邊），爬到頂端 `top` 就翻上去、往前走 `across` 遠。
    /// `window`：爬的是哪個視窗、它上一格的底邊（每一格跟著它現在的樣子走）；
    /// `None` = 禁止範圍，是看不見的牆，爬的那段亮紅光。
    ClimbOver {
        side: f32,
        top: f32,
        across: f32,
        window: Option<(isize, f32)>,
    },
    /// 講話（頭上有對話泡泡）。
    Talk {
        until: f64,
    },
    /// 電腦在放音樂：左右搖擺、輕輕彈，偶爾冒音符；音樂停了就不搖。
    Dance {
        until: f64,
    },
    /// 鑽進冒出來的紙箱：跳進去、只露出頭左右張望，`until` 時跳出來（紙箱由繪圖層照 `Pose::box_alpha` 畫）。
    Boxed {
        until: f64,
    },
    /// 分身術：左右冒出兩隻半透明的分身蹦蹦跳跳，最後縮回本尊身上（分身由繪圖層照 `Pose::clones` 畫）。
    /// `merged` = 合體的星星冒過了。
    Clones {
        merged: bool,
    },
    Spin,
    /// 往 `dir` 翻滾一段。
    Roll {
        dir: f32,
    },
    /// 追著滑鼠跑；`critter` = 追的是飛來的小蟲。
    Chase {
        until: f64,
        critter: bool,
    },
    /// 被牆邊晃的滑鼠引過去，跑到那條邊就爬上去。沒有時限：每一格都往那條邊前進，走不動就放棄。
    Lured {
        lure: Lure,
    },
    /// 撲向滑鼠或小蟲。
    Pounce {
        dir: f32,
    },
    /// 被甩暈，搖搖晃晃站不穩；`respun` = 中途那次螺旋已經冒過了。
    Dizzy {
        respun: bool,
    },
    /// 去拿桌面上的點心或球；`stepping` = 正在走過去（`false` = 東西還在空中，站在底下等）。
    Fetch {
        stepping: bool,
    },
    Eat,
    /// 站在視窗邊緣蹲低，接著跳出去（`Leap` 決定跳到哪）。
    Crouch {
        leap: Leap,
    },
    /// 照劇本走（幫我決定）：主程式一步一步下指令。
    Script(Act),
}

/// 劇本的一步。做完一步停在 `Await`，等主程式下一步；這段期間牠不會自己跑去做別的事（散步、追滑鼠、吃點心、睡覺）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Act {
    /// 站著等（`Pet::script_watch` 開著時看著滑鼠：使用者在寫紙條）。
    Await,
    /// 走到 `x`（腳底），到了或過不去就停下來等。
    Approach { x: f32 },
    /// 低頭聞一聞，`secs` 秒。
    Sniff { secs: f32 },
}

/// 一次跳躍：落到 `(x, y)`（腳底），弧線最高點在 `apex_y`。
/// 有 `grab` 的是跳去抓對面視窗的側邊：`x` 是側邊、最高點就在那裡碰到側邊，然後往上爬。
/// `miss`：硬跳，`(x, y)` 在對面邊緣前面一點點的空中，會掉下去。
#[derive(Debug, Clone, Copy, PartialEq)]
struct Leap {
    x: f32,
    y: f32,
    apex_y: f32,
    grab: Option<Grab>,
    miss: bool,
}

/// 跳過去要抓住的視窗側邊（`side` 同 `Mode::ClimbOver`：視窗在牠的哪一邊）。
#[derive(Debug, Clone, Copy, PartialEq)]
struct Grab {
    window: isize,
    side: f32,
    across: f32,
}

/// 一個點有沒有被人來回晃：`SHAKE_WINDOW_SECS` 內換方向夠多次。
#[derive(Debug, Default)]
struct Shake {
    /// 上一次算進去的位置、那一下往哪晃、最近幾次換方向的時間。
    anchor: Option<(f32, f32)>,
    dir: (f32, f32),
    reversals: Vec<f64>,
}

impl Shake {
    fn reset(&mut self) {
        self.anchor = None;
        self.reversals.clear();
    }

    /// 點現在在 `at`。每一下至少 `step` 遠才算（`axes`：左右、上下各算不算）；換方向滿 `reversals` 次回傳 `true`，重新數起。
    fn moved_to(
        &mut self,
        at: (f32, f32),
        axes: (f32, f32),
        step: f32,
        reversals: usize,
        now: f64,
    ) -> bool {
        let anchor = self.anchor.get_or_insert(at);
        let d = ((at.0 - anchor.0) * axes.0, (at.1 - anchor.1) * axes.1);
        if d.0.hypot(d.1) < step {
            return false;
        }
        *anchor = at;
        if d.0 * self.dir.0 + d.1 * self.dir.1 < 0.0 {
            self.reversals.push(now);
        }
        self.dir = d;
        self.reversals.retain(|t| now - t <= SHAKE_WINDOW_SECS);
        if self.reversals.len() < reversals {
            return false;
        }
        self.reversals.clear();
        true
    }
}

#[derive(Debug, Clone, Copy)]
struct Press {
    start_x: f32,
    start_y: f32,
    grab_dx: f32,
    grab_dy: f32,
    dragging: bool,
}

/// 畫這一格要用的姿勢；比例、角度、位移都是「引擎墊底效果」，圖夠順時由繪圖層忽略。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pose {
    pub state: &'static str,
    pub scale_x: f32,
    pub scale_y: f32,
    pub rotation_deg: f32,
    pub pivot: Pivot,
    /// 往上為負（以桌寵身高 = 1 為單位）。
    pub lift: f32,
    pub flip: bool,
    /// 睡覺時 Zzz 的動畫時間（秒）。
    pub zzz: Option<f32>,
    /// 貼在牆上（-1 左牆、1 右牆）：繪圖層把桌寵轉成腳貼著牆；`lift` 這時代表離牆的距離。
    pub climb: Option<f32>,
    /// 爬牆圖的 `FrameSize::tuck` 用幾成（0～1）：準備跳下來時收回 0，接到空中的圖才不會突然往下掉一截。
    pub tuck: f32,
    /// 動作停在目前這一格、不往下播：沿著牆滑、準備跳下來時，爬牆的動作繼續播會像在原地空爬。
    pub still: bool,
    /// 腳邊的紙箱（0 = 沒有）：繪圖層把箱子後半畫在桌寵後面、前半畫在前面。
    pub box_alpha: f32,
    /// 分身：繪圖層在桌寵後面左右各畫一隻，用跟本尊同一張圖。
    pub clones: Option<Clones>,
}

/// 左右兩隻分身的樣子（以桌寵身高計）：離本尊多遠、各自彈多高（往上為負）、多大、多透明。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Clones {
    pub offset: f32,
    pub lift: [f32; 2],
    pub scale: f32,
    pub alpha: f32,
}

pub struct Pet {
    pub x: f32,
    pub y: f32,
    mode: Mode,
    mode_start: f64,
    facing_left: bool,
    press: Option<Press>,
    last_pointer_x: f32,
    last_pointer_y: f32,
    drag_vx: f32,
    drag_vy: f32,
    drag_angle: f32,
    drag_angle_vel: f32,
    last_sweat: f64,
    hover_last_x: Option<f32>,
    hover_dir: f32,
    reversals: Vec<f64>,
    /// 逗牠：滑鼠有沒有在牠旁邊用力來回晃。
    tease: Shake,
    /// 引誘爬牆：滑鼠有沒有貼著牆邊晃。跟 `tease` 分開數，牆邊輕輕晃的次數才不會算成逗牠。
    lure_shake: Shake,
    /// 牠抓著的視窗有沒有被人來回狂甩。
    window_shake: Shake,
    /// 剛從哪個視窗被甩下來：落地前不會又落回它頂上。
    shaken_off: Option<isize>,
    lean: f32,
    /// 開始張望時面向哪邊（張望完要轉回來）。
    look_origin_left: bool,
    /// 上一次看到的活潑程度（決定待機多久）。
    activity: Activity,
    /// 畫翻滾角度時把速度換回 DIP 用（最近一次的環境值）。
    px_per_dip_hint: f32,
    /// 正在轉身：(轉身前面向左, 開始時間)。
    turn_from: Option<(bool, f64)>,
    last_facing_left: bool,
    emotes: Vec<Emote>,
    happenings: Vec<Happening>,
    /// 站在哪個視窗上：(視窗, 上一格看到的視窗左邊緣)。
    riding: Option<(isize, f32)>,
    last_ride_notice: f64,
    /// 放棄搆不到的東西之後，這個時間以前不再理它。
    ignore_item_until: f64,
    /// 這一份要吃多久（點心、便當不一樣）。
    eat_secs: f32,
    /// 正在嚼的是拖給牠的檔案（`chew`）：嘴邊沒有點心，嚼完也不算吃了點心。
    chewing_files: bool,
    /// 撲完小蟲喘口氣、或追不到放棄之後，這個時間以前不追。
    ignore_critter_until: f64,
    /// 最近幾次被用力甩出去的時間（算頭暈用，只留時間窗內的）。
    throws: Vec<f64>,
    /// 甩夠多次了，下一次落地就頭暈。
    dizzy_pending: bool,
    /// 最近一次撞上看不見的牆：(牆線 x, 撞到的高度, 時間)。
    bump: Option<(Glow, f64)>,
    /// 正在空中、要抓住的視窗側邊（跳過去抓側邊時才有）。
    grab: Option<Grab>,
    /// 硬跳沒跳到：掉過這個高度（對面的頂端）時冒汗。
    miss_y: Option<f32>,
    /// 最近一次 `update` 的時間（判斷要不要睡時用）。
    last_now: f64,
    /// 專注中被點了：這個時間以前不因為專注睡著。
    focus_awake_until: f64,
    /// 現在這一覺是專注睡的（專注結束時伸懶腰醒來，不算使用者回來了）。
    focus_slept: bool,
    /// 照劇本走中（`begin_script` 到 `end_script`）：閒下來就停在 `Act::Await`，不挑下一個動作。
    script: bool,
    /// 劇本裡等下一步時看著滑鼠（使用者在寫紙條）。
    script_watch: bool,
    rng: u64,
}

impl Pet {
    pub fn new(x: f32, y: f32, now: f64, seed: u64) -> Self {
        let mut pet = Self {
            x,
            y,
            mode: Mode::Idle { until: now },
            mode_start: now,
            facing_left: false,
            press: None,
            last_pointer_x: x,
            last_pointer_y: y,
            drag_vx: 0.0,
            drag_vy: 0.0,
            drag_angle: 0.0,
            drag_angle_vel: 0.0,
            last_sweat: f64::NEG_INFINITY,
            hover_last_x: None,
            hover_dir: 0.0,
            reversals: Vec::new(),
            tease: Shake::default(),
            lure_shake: Shake::default(),
            window_shake: Shake::default(),
            shaken_off: None,
            lean: 0.0,
            look_origin_left: false,
            activity: Activity::default(),
            px_per_dip_hint: 1.0,
            turn_from: None,
            last_facing_left: false,
            emotes: Vec::new(),
            happenings: Vec::new(),
            riding: None,
            last_ride_notice: f64::NEG_INFINITY,
            ignore_item_until: f64::NEG_INFINITY,
            eat_secs: EAT_SECS,
            chewing_files: false,
            ignore_critter_until: f64::NEG_INFINITY,
            throws: Vec::new(),
            dizzy_pending: false,
            bump: None,
            grab: None,
            miss_y: None,
            last_now: 0.0,
            focus_awake_until: f64::NEG_INFINITY,
            focus_slept: false,
            script: false,
            script_watch: false,
            rng: seed | 1,
        };
        pet.set_idle(now);
        pet
    }

    pub fn is_dragging(&self) -> bool {
        matches!(self.mode, Mode::Drag)
    }

    pub fn state(&self) -> &'static str {
        match self.mode {
            Mode::Idle { .. } => states::IDLE,
            Mode::Walk { .. } => states::WALK,
            Mode::Drag => states::DRAG,
            Mode::Fall { .. } => states::FALL,
            Mode::Land => states::LAND,
            Mode::Sleep => states::SLEEP,
            Mode::Happy | Mode::Petted => states::HAPPY,
            Mode::Notify => states::NOTIFY,
            Mode::Hop => states::HOP,
            Mode::Look => states::LOOK,
            Mode::Stretch => states::WAKE,
            Mode::Climb { .. }
            | Mode::Cling { .. }
            | Mode::Slide { .. }
            | Mode::ClimbOver { .. } => states::CLIMB,
            Mode::Doze => states::DOZE,
            Mode::Yawn => states::YAWN,
            Mode::Sit { .. } => states::SIT,
            Mode::Talk { .. } => states::TALK,
            Mode::Dance { .. } | Mode::Boxed { .. } | Mode::Clones { .. } => states::IDLE,
            Mode::Spin => states::SPIN,
            Mode::Roll { .. } => states::ROLL,
            Mode::Chase { .. } | Mode::Lured { .. } => states::WALK,
            Mode::Pounce { .. } => states::HOP,
            Mode::Fetch { stepping: true } => states::WALK,
            Mode::Fetch { stepping: false } => states::IDLE,
            Mode::Eat => states::EAT,
            Mode::Dizzy { .. } => states::DIZZY,
            Mode::Crouch { .. } => states::LAND,
            Mode::Script(Act::Await) => states::IDLE,
            Mode::Script(Act::Approach { .. }) => states::WALK,
            Mode::Script(Act::Sniff { .. }) => states::LOOK,
        }
    }

    pub fn desired_fps(&self) -> u32 {
        match self.mode {
            Mode::Sleep => FPS_SLEEP,
            Mode::Idle { .. } => FPS_IDLE,
            _ => FPS_ACTIVE,
        }
    }

    /// 這一格新冒出來的表情（取走後清空）。
    pub fn drain_emotes(&mut self) -> Vec<Emote> {
        std::mem::take(&mut self.emotes)
    }

    /// 正站著、爬著、跳過去要抓的是哪個視窗（主程式會每一格追蹤那個視窗，拖動時才跟得緊）。
    pub fn attached_window(&self) -> Option<isize> {
        self.grab.map(|g| g.window).or(self.held_window())
    }

    /// 正站著或爬著的是哪個視窗（視窗動，牠就跟著動）。
    fn held_window(&self) -> Option<isize> {
        match self.mode {
            Mode::ClimbOver { window, .. } => window.map(|(w, _)| w),
            // `riding` 可能還留著離開前的那個。
            Mode::Drag | Mode::Fall { .. } => None,
            _ => self.riding.map(|(w, _)| w),
        }
    }

    /// 這一格發生的事（取走後清空）。
    pub fn drain_happenings(&mut self) -> Vec<Happening> {
        std::mem::take(&mut self.happenings)
    }

    fn happen(&mut self, h: Happening) {
        const MAX_PENDING: usize = 8;
        if self.happenings.len() < MAX_PENDING {
            self.happenings.push(h);
        }
    }

    /// 旁邊冒出紙箱，鑽進去待 `secs` 秒。只有閒著（待機、坐著、張望、跟著搖）時才鑽；回傳有沒有鑽進去。
    pub fn enter_box(&mut self, secs: f32, now: f64) -> bool {
        if !matches!(
            self.mode,
            Mode::Idle { .. }
                | Mode::Sit { .. }
                | Mode::Look
                | Mode::Dance { .. }
                | Mode::Script(Act::Await)
        ) {
            return false;
        }
        self.emote(Emote::Dust {
            drop: DUST_NORMAL_DROP,
        });
        self.set_mode(
            Mode::Boxed {
                until: now + secs as f64,
            },
            now,
        );
        true
    }

    /// 分身術。只有閒著（待機、坐著、張望、跟著搖）時才變；回傳有沒有變。
    pub fn split(&mut self, now: f64) -> bool {
        if !matches!(
            self.mode,
            Mode::Idle { .. } | Mode::Sit { .. } | Mode::Look | Mode::Dance { .. }
        ) {
            return false;
        }
        self.emote(Emote::Dust {
            drop: DUST_NORMAL_DROP,
        });
        self.set_mode(Mode::Clones { merged: false }, now);
        true
    }

    /// 開始照劇本走。爬在牆上、被拎著、在空中的，先放牠落地（落地之後停在 `Act::Await`）。
    pub fn begin_script(&mut self, now: f64) {
        self.script = true;
        self.script_watch = true;
        match self.mode {
            Mode::Climb { .. }
            | Mode::Cling { .. }
            | Mode::Slide { .. }
            | Mode::ClimbOver { .. } => {
                self.set_mode(Mode::Fall { vx: 0.0, vy: 0.0 }, now);
            }
            Mode::Drag | Mode::Fall { .. } | Mode::Land | Mode::Crouch { .. } => {}
            _ => self.set_mode(Mode::Script(Act::Await), now),
        }
    }

    /// 劇本走完（或中途收掉），回到平常自己找事做。
    pub fn end_script(&mut self, now: f64) {
        self.script = false;
        if matches!(self.mode, Mode::Script(_)) {
            self.set_idle(now);
        }
    }

    /// 等下一步時要不要看著滑鼠。
    pub fn script_watch(&mut self, on: bool) {
        self.script_watch = on;
    }

    /// 站在地上等下一步（上一步做完了、被點一下開心完了、被甩出去落地了都會回到這裡）。
    pub fn script_waiting(&self) -> bool {
        matches!(self.mode, Mode::Script(Act::Await))
    }

    /// 下劇本的一步；只有在等下一步時才接（被拎著、正在跳的時候不理）。
    pub fn script_act(&mut self, act: Act, now: f64) -> bool {
        if !self.script_waiting() {
            return false;
        }
        self.set_mode(Mode::Script(act), now);
        true
    }

    /// 劇本裡撲過去（跟撲小蟲同一個動作），落地後回到等下一步。
    pub fn script_pounce(&mut self, dir: f32, now: f64) -> bool {
        if !self.script_waiting() {
            return false;
        }
        self.facing_left = dir < 0.0;
        self.emote(Emote::Note);
        self.set_mode(Mode::Pounce { dir }, now);
        true
    }

    /// 劇本裡冒個表情。
    pub fn script_emote(&mut self, e: Emote) {
        self.emote(e);
    }

    /// 面向左邊是 -1、右邊是 1。
    pub fn facing(&self) -> f32 {
        if self.facing_left { -1.0 } else { 1.0 }
    }

    /// 轉向 `x` 那一邊。
    pub fn face_toward(&mut self, x: f32) {
        if (x - self.x).abs() > 1.0 {
            self.facing_left = x < self.x;
        }
    }

    /// 撲一下往前跳多遠（實體像素）：起跳到落地之間照 `POUNCE_SPEED_HEIGHTS` 前進。
    pub fn pounce_distance(pet_height: f32) -> f32 {
        POUNCE_SPEED_HEIGHTS * pet_height * POUNCE.secs * (1.0 - JUMP_CROUCH - JUMP_LAND)
    }

    /// 這一層能走的左右範圍（腳底中心點）。
    pub fn floor_span(env: &Env) -> (f32, f32) {
        walk_bounds(env)
    }

    /// 馬上開始跟著音樂搖（`--frames` 的劇本用；平常是閒著時自己挑到）。音樂沒在放的話下一格就停。
    pub fn dance(&mut self, now: f64) {
        let until = now + DANCE_SECS.1 as f64;
        self.set_mode(Mode::Dance { until }, now);
    }

    /// 開口講話 `secs` 秒：只有在原地閒著時才換成講話動作（走路、睡覺、被拎著就照原本的動作，泡泡照樣出現）。
    pub fn talk(&mut self, secs: f32, now: f64) {
        if matches!(
            self.mode,
            Mode::Idle { .. }
                | Mode::Dance { .. }
                | Mode::Sit { .. }
                | Mode::Look
                | Mode::Talk { .. }
        ) {
            self.set_mode(
                Mode::Talk {
                    until: now + secs as f64,
                },
                now,
            );
        }
    }

    /// 開心地跳一下（紀念日）。
    pub fn cheer(&mut self, now: f64) {
        if !matches!(
            self.mode,
            Mode::Drag
                | Mode::Fall { .. }
                | Mode::Climb { .. }
                | Mode::Cling { .. }
                | Mode::Slide { .. }
                | Mode::ClimbOver { .. }
        ) {
            self.emote(Emote::Hearts);
            self.set_mode(Mode::Happy, now);
        }
    }

    /// 泡泡被收掉（使用者點掉、或被提醒卡蓋過）時不要繼續張嘴。
    pub fn stop_talking(&mut self, now: f64) {
        if matches!(self.mode, Mode::Talk { .. }) {
            self.set_idle(now);
        }
    }

    fn emote(&mut self, e: Emote) {
        // 一格之內最多幾個，表情佇列不會無限長大。
        const MAX_PENDING: usize = 8;
        if self.emotes.len() < MAX_PENDING {
            self.emotes.push(e);
        }
    }

    /// 有沒有卡片在等使用者；每一格都可以呼叫（重複呼叫不會重播動作）。
    pub fn set_attention(&mut self, on: bool, now: f64) {
        let calm = matches!(
            self.mode,
            Mode::Idle { .. }
                | Mode::Dance { .. }
                | Mode::Boxed { .. }
                | Mode::Clones { .. }
                | Mode::Walk { .. }
                | Mode::Sleep
                | Mode::Happy
                | Mode::Hop
                | Mode::Look
                | Mode::Stretch
                | Mode::Doze
                | Mode::Yawn
                | Mode::Sit { .. }
                | Mode::Petted
                | Mode::Climb { .. }
                | Mode::Cling { .. }
                | Mode::Slide { .. }
                | Mode::ClimbOver { .. }
                | Mode::Talk { .. }
                | Mode::Spin
                | Mode::Roll { .. }
                | Mode::Chase { .. }
                | Mode::Lured { .. }
                | Mode::Pounce { .. }
                | Mode::Fetch { .. }
                | Mode::Eat
                | Mode::Dizzy { .. }
        );
        match (on, self.mode) {
            (true, _) if calm => {
                self.emote(Emote::Alert);
                self.set_mode(Mode::Notify, now);
            }
            (false, Mode::Notify) => self.set_idle(now),
            _ => {}
        }
    }

    /// 回傳 `true` = 剛落地（呼叫端可以趁這時存位置）。
    pub fn input(&mut self, input: Input, now: f64, env: &Env) -> bool {
        match input {
            Input::PointerDown { x, y } => {
                self.focus_awake_until = now + FOCUS_REWAKE_SECS;
                self.press = Some(Press {
                    start_x: x,
                    start_y: y,
                    grab_dx: x - self.x,
                    grab_dy: y - self.y,
                    dragging: false,
                });
                self.last_pointer_x = self.x;
                self.last_pointer_y = self.y;
            }
            Input::PointerMove { x, y } => {
                let Some(mut press) = self.press else {
                    return false;
                };
                if !press.dragging {
                    let threshold = DRAG_THRESHOLD_DIP * env.px_per_dip;
                    if (x - press.start_x).hypot(y - press.start_y) < threshold {
                        return false;
                    }
                    press.dragging = true;
                    self.press = Some(press);
                    self.drag_vx = 0.0;
                    self.drag_vy = 0.0;
                    self.drag_angle = 0.0;
                    self.drag_angle_vel = 0.0;
                    self.set_mode(Mode::Drag, now);
                }
                self.x = x - press.grab_dx;
                self.y = y - press.grab_dy;
            }
            Input::PointerUp => {
                let Some(press) = self.press.take() else {
                    return false;
                };
                if press.dragging {
                    // 甩著放手會帶著速度飛出去。
                    let max = MAX_THROW_DIP * env.px_per_dip;
                    let (vx, vy) = (self.drag_vx.clamp(-max, max), self.drag_vy.clamp(-max, max));
                    let speed_dip = vx.hypot(vy) / env.px_per_dip;
                    self.happen(Happening::Thrown { speed_dip });
                    if speed_dip >= DIZZY_THROW_SPEED_DIP {
                        self.throws.retain(|t| now - t <= DIZZY_WINDOW_SECS);
                        self.throws.push(now);
                        if self.throws.len() >= DIZZY_THROWS {
                            self.throws.clear();
                            self.dizzy_pending = true;
                        }
                    }
                    self.shaken_off = None;
                    self.set_mode(Mode::Fall { vx, vy }, now);
                } else {
                    let during = match self.mode {
                        Mode::Sleep | Mode::Doze | Mode::Yawn => ClickedDuring::Drowsy,
                        Mode::Eat => ClickedDuring::Eating,
                        _ => ClickedDuring::Awake,
                    };
                    // 點一下是叫牠（核心接著回答「等一下有什麼事」）：轉頭張望一下，愛心和開心的跳留給摸頭。
                    self.happen(Happening::Clicked { during });
                    if self.rand01() < SPIN_ON_CLICK_CHANCE {
                        self.set_mode(Mode::Spin, now);
                    } else {
                        self.set_mode(Mode::Look, now);
                    }
                }
            }
            Input::Hover { x } => self.hover(x, now),
        }
        false
    }

    /// 摸摸頭：滑鼠在身上來回晃，短時間內換方向夠多次就開心。
    fn hover(&mut self, x: f32, now: f64) {
        if !matches!(
            self.mode,
            Mode::Idle { .. }
                | Mode::Dance { .. }
                | Mode::Walk { .. }
                | Mode::Hop
                | Mode::Look
                | Mode::Stretch
                | Mode::Doze
                | Mode::Yawn
                | Mode::Sit { .. }
                | Mode::Talk { .. }
        ) {
            self.hover_last_x = None;
            return;
        }
        let Some(last) = self.hover_last_x.replace(x) else {
            return;
        };
        let dx = x - last;
        if dx.abs() < PET_MIN_STEP_PX {
            return;
        }
        let dir = dx.signum();
        if self.hover_dir != 0.0 && dir != self.hover_dir {
            self.reversals.push(now);
        }
        self.hover_dir = dir;
        self.reversals.retain(|t| now - t <= PET_WINDOW_SECS);
        if self.reversals.len() >= PET_REVERSALS {
            self.reversals.clear();
            self.emote(Emote::Hearts);
            self.happen(Happening::Petted);
            self.set_mode(Mode::Petted, now);
        }
    }

    /// 推進一格。回傳 `true` = 這一格剛落地。
    pub fn update(&mut self, now: f64, dt: f32, env: &Env) -> bool {
        self.last_now = now;
        let mut landed = false;
        if self.script {
            // 照劇本走：不被點心、滑鼠、小蟲引開。
        } else if env.held {
            // 滑鼠停在牠或框上：走到一半的停下來，也不被點心、滑鼠、小蟲引開；移開再繼續。
            if matches!(
                self.mode,
                Mode::Walk { .. }
                    | Mode::Roll { .. }
                    | Mode::Chase { .. }
                    | Mode::Lured { .. }
                    | Mode::Fetch { .. }
            ) {
                self.set_idle(now);
            }
        } else if self.notices_item(env, now) {
            self.emote(Emote::Alert);
            self.set_mode(Mode::Fetch { stepping: true }, now);
        } else if let Some(mode) = self.teased(env, now) {
            self.emote(Emote::Alert);
            self.set_mode(mode, now);
        } else if self.notices_critter(env, now) {
            self.emote(Emote::Alert);
            self.set_mode(
                Mode::Chase {
                    until: now + CRITTER_CHASE_SECS as f64,
                    critter: true,
                },
                now,
            );
        }
        if self.shake_off(env, now) {
            return false;
        }
        let t = (now - self.mode_start) as f32;
        match self.mode {
            Mode::Idle { until } => {
                self.stand(env, now);
                self.look_at_cursor(env);
                if matches!(self.mode, Mode::Idle { .. })
                    && let Some(b) = self.block_at(self.x, self.y, env)
                {
                    // 被放進禁止範圍裡：走出去。
                    self.walk_out_of(b, env, now);
                } else if self.should_sleep(env) {
                    self.set_mode(Mode::Sleep, now);
                } else if now >= until {
                    self.pick_next_activity(now, env);
                }
            }
            Mode::Talk { until } => {
                self.stand(env, now);
                self.look_at_cursor(env);
                if self.should_sleep(env) {
                    self.set_mode(Mode::Sleep, now);
                } else if now >= until {
                    self.set_idle(now);
                }
            }
            Mode::Clones { merged } => {
                self.stand(env, now);
                if !merged && t >= CLONE_SECS - CLONE_REST_SECS {
                    self.emote(Emote::Star);
                    self.mode = Mode::Clones { merged: true };
                }
                if t >= CLONE_SECS {
                    self.set_idle(now);
                }
            }
            Mode::Boxed { until } => {
                self.stand(env, now);
                let inside = t > BOX_HOP_SECS && (until - now) as f32 > BOX_HOP_SECS;
                if now >= until {
                    self.emote(Emote::Dust {
                        drop: DUST_NORMAL_DROP,
                    });
                    self.set_idle(now);
                } else if inside && (t / BOX_PEEK_SECS).floor() > ((t - dt) / BOX_PEEK_SECS).floor()
                {
                    self.facing_left = !self.facing_left;
                }
            }
            Mode::Dance { until } => {
                self.stand(env, now);
                if self.should_sleep(env) {
                    self.set_mode(Mode::Sleep, now);
                } else if !env.music || now >= until {
                    self.set_idle(now);
                } else if (t / DANCE_NOTE_EVERY_SECS).floor()
                    > ((t - dt) / DANCE_NOTE_EVERY_SECS).floor()
                {
                    self.emote(Emote::Note);
                }
            }
            Mode::Sit { until } => {
                self.stand(env, now);
                if self.should_sleep(env) {
                    self.set_mode(Mode::Sleep, now);
                } else if now >= until {
                    self.set_idle(now);
                }
            }
            Mode::Walk {
                dir,
                until,
                speed_mul,
            } => {
                self.stand(env, now);
                if !matches!(self.mode, Mode::Walk { .. }) {
                    return false;
                }
                // 在禁止範圍裡的要先走出去，滑鼠擋著也走。
                if self.cursor_in_way(dir, 0.0, env) && self.block_at(self.x, self.y, env).is_none()
                {
                    self.set_idle(now);
                    return false;
                }
                let ease = walk_ease(t, (until - now) as f32);
                let speed = env.walk_speed_dip.unwrap_or(DEFAULT_WALK_SPEED_DIP)
                    * env.px_per_dip
                    * speed_mul
                    * ease;
                let prev_x = self.x;
                self.x += dir * speed * dt;
                if let Some(b) = self.entering_block(prev_x, env) {
                    if self.start_climb_over(b, dir, env, now) {
                        return false;
                    }
                    // 翻不過去（頂端上面沒空間、另一頭下不來）：當成牆，轉頭。
                    let wall = if dir > 0.0 { b.left } else { b.right };
                    self.bump = Some((
                        Glow::Wall {
                            x: wall,
                            y: self.y - env.pet_height / 2.0,
                        },
                        now,
                    ));
                    self.x = prev_x;
                    self.mode = Mode::Walk {
                        dir: -dir,
                        until,
                        speed_mul,
                    };
                    self.facing_left = dir > 0.0;
                    return false;
                }
                if self.climb_window_edge(prev_x, dir, env, now) {
                    return false;
                }
                if self.at_platform_edge(prev_x, dir, env, now) {
                    return false;
                }
                let (lo, hi) = walk_bounds(env);
                let mut dir = dir;
                let mut hit_wall = None;
                if self.x <= lo {
                    self.x = lo;
                    dir = 1.0;
                    hit_wall = (lo <= env.min_x).then_some(-1.0);
                } else if self.x >= hi {
                    self.x = hi;
                    dir = -1.0;
                    hit_wall = (hi >= env.max_x).then_some(1.0);
                }
                self.facing_left = dir < 0.0;
                self.mode = Mode::Walk {
                    dir,
                    until,
                    speed_mul,
                };
                // 撞到活動範圍的邊（看不見的牆）轉頭：那一段亮一下，轉頭走開後再淡掉。
                if let Some(side) = hit_wall
                    && (if side < 0.0 {
                        env.invisible_walls.0
                    } else {
                        env.invisible_walls.1
                    })
                {
                    let wall = if side < 0.0 {
                        env.wall_left
                    } else {
                        env.wall_right
                    };
                    self.bump = Some((
                        Glow::Wall {
                            x: wall,
                            y: self.y - env.pet_height / 2.0,
                        },
                        now,
                    ));
                }
                if let Some(side) = hit_wall
                    && self.may_climb(env)
                {
                    self.start_climb(side, env, now);
                    return false;
                }
                if self.should_sleep(env) {
                    self.set_mode(Mode::Sleep, now);
                } else if now >= until {
                    self.set_idle(now);
                }
            }
            Mode::Drag => {
                let vx = (self.x - self.last_pointer_x) / dt.max(1e-3);
                let vy = (self.y - self.last_pointer_y) / dt.max(1e-3);
                self.last_pointer_x = self.x;
                self.last_pointer_y = self.y;
                let k = (dt * 12.0).min(1.0);
                self.drag_vx += (vx - self.drag_vx) * k;
                self.drag_vy += (vy - self.drag_vy) * k;
                let target = (-self.drag_vx * DRAG_ANGLE_PER_SPEED / env.px_per_dip)
                    .clamp(-DRAG_MAX_ANGLE, DRAG_MAX_ANGLE);
                let accel =
                    (target - self.drag_angle) * DRAG_SPRING - self.drag_angle_vel * DRAG_DAMPING;
                self.drag_angle_vel += accel * dt;
                self.drag_angle += self.drag_angle_vel * dt;
                if self.drag_vx.abs() > SWEAT_SPEED_DIP * env.px_per_dip
                    && now - self.last_sweat >= SWEAT_EVERY_SECS
                {
                    self.last_sweat = now;
                    self.emote(Emote::Sweat);
                }
            }
            Mode::Fall { vx, vy } => {
                let (prev_x, prev_y) = (self.x, self.y);
                let mut vy = vy + GRAVITY_DIP * env.px_per_dip * dt;
                let mut vx = vx * (1.0 - AIR_DRAG * dt).max(0.0);
                self.y += vy * dt;
                self.x += vx * dt;
                // 往上飛撞到頂端（活動範圍的頂、螢幕上緣）：擋下來，不會飛出去。
                let head_room = env.ceiling + env.pet_height;
                if vy < 0.0 && self.y < head_room && prev_y >= head_room {
                    self.y = head_room;
                    vy = 0.0;
                    if env.invisible_ceiling {
                        self.bump = Some((
                            Glow::Floor {
                                x: self.x,
                                y: env.ceiling,
                            },
                            now,
                        ));
                    }
                }
                // 從側面撞上禁止範圍就彈回來；從頂端邊緣走下去時腳已經離開頂端、半個身體還壓在上面，
                // 整個推到範圍外再往下掉（正上方掉下來會落在頂端，下面的平台判斷處理）。
                if self.block_at(prev_x, prev_y, env).is_none()
                    && let Some(b) = self.block_at(self.x, self.y, env)
                {
                    if prev_y > b.top {
                        let wall = if self.x > prev_x { b.left } else { b.right };
                        self.bump = Some((
                            Glow::Wall {
                                x: wall,
                                y: self.y - env.pet_height / 2.0,
                            },
                            now,
                        ));
                        self.x = prev_x;
                        vx = -vx * WALL_BOUNCE;
                    } else if self.x < b.left || self.x > b.right {
                        self.x = if self.x < b.left {
                            b.left - env.pet_half_width
                        } else {
                            b.right + env.pet_half_width
                        };
                    }
                }
                // 往螢幕邊飛就反彈；從牆上往外跳時人在邊界外但正在往內飛，不算撞牆。
                if (self.x < env.min_x && vx < 0.0) || (self.x > env.max_x && vx > 0.0) {
                    let left = vx < 0.0;
                    if (left && env.invisible_walls.0) || (!left && env.invisible_walls.1) {
                        let wall = if left { env.wall_left } else { env.wall_right };
                        self.bump = Some((
                            Glow::Wall {
                                x: wall,
                                y: self.y - env.pet_height / 2.0,
                            },
                            now,
                        ));
                    }
                    self.x = self.x.clamp(env.min_x, env.max_x);
                    vx = -vx * WALL_BOUNCE;
                }
                self.facing_left = vx < 0.0 || (vx == 0.0 && self.facing_left);
                if self.miss_y.is_some_and(|y| self.y > y) {
                    self.miss_y = None;
                    self.emote(Emote::Sweat);
                }
                // 跳去抓視窗側邊：碰到側邊那一刻貼上去往上爬（已經高過頂端的話就讓牠落在頂上）。
                if let Some(g) = self.grab
                    && let Some(edge) = env.window_side(g.window, g.side)
                    && (prev_x - edge.x) * (self.x - edge.x) <= 0.0
                    && self.y > edge.top
                    && edge.in_reach(self.y, env)
                {
                    self.y = self.y.min(edge.reach);
                    self.climb_window(edge, g.side, g.across, now);
                    return false;
                }
                // 往下掉時穿過某個平台的高度 → 落在上面（往上飛時不會被擋）。
                let platform = (vy > 0.0)
                    .then(|| {
                        env.platforms
                            .iter()
                            .filter(|p| {
                                Some(p.window) != self.shaken_off
                                    && p.y >= prev_y
                                    && p.y <= self.y
                                    && self.x >= p.left
                                    && self.x <= p.right
                            })
                            .min_by(|a, b| a.y.total_cmp(&b.y))
                    })
                    .flatten();
                if let Some(top) = platform
                    .map(|p| p.y)
                    .or((self.y >= env.ground_y).then_some(env.ground_y))
                {
                    // 落在哪就站在哪：起飛前站的視窗還在原地的話，不換掉會被 `stand` 拉回去。
                    self.riding = platform.map(|p| (p.window, p.window_left));
                    self.grab = None;
                    self.miss_y = None;
                    self.shaken_off = None;
                    self.y = top;
                    let g = GRAVITY_DIP * env.px_per_dip;
                    self.emote(Emote::Dust {
                        drop: vy.max(0.0).powi(2) / (2.0 * g) / env.pet_height,
                    });
                    self.set_mode(Mode::Land, now);
                    landed = true;
                } else {
                    self.mode = Mode::Fall { vx, vy };
                }
            }
            Mode::Spin => {
                self.stand(env, now);
                self.finish_after(t, SPIN_SECS, now);
            }
            Mode::Roll { dir } => {
                let (lo, hi) = walk_bounds(env);
                self.slide_to(
                    (self.x + dir * ROLL_DIST_HEIGHTS * env.pet_height / ROLL_SECS * dt)
                        .clamp(lo, hi),
                    env,
                );
                self.stand(env, now);
                if matches!(self.mode, Mode::Roll { .. }) {
                    self.finish_after(t, ROLL_SECS, now);
                }
            }
            Mode::Chase { until, critter } => {
                self.stand(env, now);
                if !matches!(self.mode, Mode::Chase { .. }) {
                    return false;
                }
                let target = if critter {
                    env.critter
                } else {
                    env.cursor
                        .filter(|c| self.cursor_reachable(*c, env, f32::INFINITY))
                };
                match target {
                    Some((cx, _)) if now < until => {
                        let dx = cx - self.x;
                        let dir = dx.signum();
                        self.facing_left = dir < 0.0;
                        let in_range = dx.abs() <= POUNCE_RANGE_HEIGHTS * env.pet_height;
                        // 撲上去會再往前衝一段。
                        let lunge = if in_range {
                            POUNCE_SPEED_HEIGHTS * env.pet_height * POUNCE.secs
                        } else {
                            0.0
                        };
                        if critter && self.cursor_in_way(dir, lunge, env) {
                            self.give_up_chase(critter, now);
                        } else if in_range {
                            self.emote(Emote::Note);
                            if critter {
                                self.happen(Happening::Pounced);
                                self.ignore_critter_until =
                                    now + POUNCE.secs as f64 + CRITTER_BREATH_SECS;
                            }
                            self.set_mode(Mode::Pounce { dir }, now);
                        } else {
                            let speed = env.walk_speed_dip.unwrap_or(DEFAULT_WALK_SPEED_DIP)
                                * env.px_per_dip
                                * CHASE_SPEED_MUL;
                            let (lo, hi) = walk_bounds(env);
                            let x = (self.x + dir * speed * dt).clamp(lo, hi);
                            if x == self.x || !self.slide_to(x, env) {
                                // 滑鼠（小蟲）在走不到的地方（範圍外、隔著禁止範圍）：放棄。
                                self.give_up_chase(critter, now);
                            }
                        }
                    }
                    _ => self.give_up_chase(critter, now),
                }
            }
            Mode::Lured { lure } => {
                self.stand(env, now);
                if !matches!(self.mode, Mode::Lured { .. }) {
                    return false;
                }
                let (lo, hi) = walk_bounds(env);
                let goal = match lure {
                    Lure::Screen { side, .. } => {
                        if side < 0.0 {
                            lo
                        } else {
                            hi
                        }
                    }
                    Lure::Window { window, dir } => {
                        let Some(edge) = env
                            .window_side(window, dir)
                            .filter(|e| e.top < self.y && e.in_reach(self.y, env))
                        else {
                            // 跑過去的路上視窗關掉、被蓋住了：放棄。
                            self.give_up_chase(false, now);
                            return false;
                        };
                        edge.x
                    }
                };
                if let Lure::Screen { side, y } = lure
                    && self.x == goal
                {
                    // 爬到滑鼠的高度：身體中間對著滑鼠（滑鼠還在牆邊就照現在的高度）。
                    let y = env
                        .cursor
                        .and_then(|c| self.lure_at(c, env))
                        .and_then(|l| match l {
                            Lure::Screen { side: s, y } if s == side => Some(y),
                            _ => None,
                        })
                        .unwrap_or(y);
                    let lowest = self.y - env.pet_height * CLIMB_MIN_RISE_HEIGHTS;
                    let highest = (env.ceiling + env.pet_height).min(lowest);
                    let target = (y + env.pet_height / 2.0).clamp(highest, lowest);
                    self.climb_wall(side, target, env, now);
                    return false;
                }
                let dir = (goal - self.x).signum();
                self.facing_left = dir < 0.0;
                let speed = env.walk_speed_dip.unwrap_or(DEFAULT_WALK_SPEED_DIP)
                    * env.px_per_dip
                    * CHASE_SPEED_MUL;
                let x = (self.x + dir * speed * dt).clamp(lo, hi);
                if let Lure::Window { window, dir } = lure
                    && (self.x - goal) * dir <= 0.0
                    && (x - goal) * dir >= 0.0
                    && let Some(edge) = env.window_side(window, dir)
                {
                    // 翻上去就停在邊上（滑鼠剛剛晃的地方），不走過整個頂端。
                    self.climb_window(edge, dir, 0.0, now);
                } else if x == self.x || !self.slide_to(x, env) {
                    // 走不過去（隔著禁止範圍）：放棄。
                    self.give_up_chase(false, now);
                }
            }
            Mode::Pounce { dir } => {
                let p = t / POUNCE.secs;
                if (JUMP_CROUCH..1.0 - JUMP_LAND).contains(&p) {
                    let (lo, hi) = walk_bounds(env);
                    self.slide_to(
                        (self.x + dir * POUNCE_SPEED_HEIGHTS * env.pet_height * dt).clamp(lo, hi),
                        env,
                    );
                }
                self.stand(env, now);
                if matches!(self.mode, Mode::Pounce { .. }) && t >= POUNCE.secs {
                    self.emote(Emote::Hearts);
                    self.set_idle(now);
                }
            }
            Mode::Fetch { .. } => {
                self.stand(env, now);
                if matches!(self.mode, Mode::Fetch { .. }) {
                    self.fetch(dt, env, now);
                }
            }
            Mode::Script(act) => {
                self.stand(env, now);
                if matches!(self.mode, Mode::Script(_)) {
                    self.run_act(act, t, dt, env, now);
                }
            }
            Mode::Eat => {
                self.stand(env, now);
                if matches!(self.mode, Mode::Eat) && t >= self.eat_secs {
                    if !std::mem::take(&mut self.chewing_files) {
                        self.happen(Happening::Ate);
                    }
                    self.emote(Emote::Hearts);
                    self.set_mode(Mode::Happy, now);
                }
            }
            Mode::Land if t >= LAND_SECS && std::mem::take(&mut self.dizzy_pending) => {
                self.emote(Emote::Dizzy);
                self.happen(Happening::Dizzy);
                self.set_mode(Mode::Dizzy { respun: false }, now);
            }
            Mode::Land => self.finish_after(t, LAND_SECS, now),
            Mode::Dizzy { respun } => {
                self.stand(env, now);
                if matches!(self.mode, Mode::Dizzy { .. }) {
                    if !respun && t >= DIZZY_RESPIN_SECS {
                        self.emote(Emote::Dizzy);
                        self.mode = Mode::Dizzy { respun: true };
                    }
                    self.finish_after(t, DIZZY_SECS, now);
                }
            }
            Mode::Happy => self.finish_after(t, HAPPY.secs, now),
            Mode::Petted => self.finish_after(t, PETTED_SECS, now),
            Mode::Hop | Mode::Look | Mode::Stretch | Mode::Doze | Mode::Yawn => {
                self.stand(env, now);
                let secs = match self.mode {
                    Mode::Hop => HOP.secs,
                    Mode::Look => LOOK_SECS,
                    Mode::Stretch => STRETCH_SECS,
                    Mode::Yawn => YAWN_SECS,
                    _ => DOZE_SECS,
                };
                if matches!(self.mode, Mode::Look) {
                    // 張望：到一半看另一邊，再轉回來。
                    let p = t / LOOK_SECS;
                    let away = (LOOK_AWAY.0..LOOK_AWAY.1).contains(&p);
                    self.facing_left = self.look_origin_left != away;
                }
                if self.should_sleep(env) {
                    self.set_mode(Mode::Sleep, now);
                } else {
                    self.finish_after(t, secs, now);
                }
            }
            Mode::Sleep => {
                self.stand(env, now);
                if self.focus_sleepy(env) {
                    // 專注後段：使用者在打字也照睡。
                    self.focus_slept = true;
                } else if self.focus_slept {
                    self.focus_slept = false;
                    if env.idle_input_secs < env.sleep_after_secs {
                        // 專注結束（或被點醒）：伸個懶腰醒來，使用者一直都在，不算「回來了」。
                        self.set_mode(Mode::Stretch, now);
                    }
                } else if env.idle_input_secs < WAKE_INPUT_SECS {
                    self.happen(Happening::Woke { slept_secs: t });
                    self.set_idle(now);
                }
            }
            Mode::Notify => self.stand(env, now),
            Mode::Climb { side, target_y } => {
                self.x = if side < 0.0 {
                    env.wall_left
                } else {
                    env.wall_right
                };
                let speed = env.walk_speed_dip.unwrap_or(DEFAULT_WALK_SPEED_DIP)
                    * env.px_per_dip
                    * CLIMB_SPEED_MUL;
                self.y -= speed * dt;
                if self.y <= target_y {
                    self.y = target_y;
                    let stop_y = slide_stop(env);
                    let next = if self.y < stop_y {
                        Mode::Slide { side, stop_y }
                    } else {
                        Mode::Cling {
                            side,
                            until: now + LEAP_WINDUP_SECS as f64,
                        }
                    };
                    self.set_mode(next, now);
                }
            }
            Mode::ClimbOver {
                side,
                mut top,
                across,
                window,
            } => {
                if let Some((window, last_bottom)) = window {
                    let edge = env.window_side(window, side).and_then(|e| {
                        // 整個視窗被搬動（上下緣動得一樣多）就跟著走；只改高度的話牠留在原地，換爬到新的頂端。
                        let moved = e.top - top;
                        let y = if (e.bottom - last_bottom - moved).abs() < 1.0 {
                            (self.y + moved).min(env.ground_y)
                        } else {
                            self.y
                        };
                        e.in_reach(y, env).then_some((e, y))
                    });
                    let Some((edge, y)) = edge else {
                        // 沒東西可以抓了。
                        self.let_go(side, env);
                        self.set_mode(Mode::Fall { vx: 0.0, vy: 0.0 }, now);
                        return false;
                    };
                    (self.x, self.y, top) = (edge.x, y, edge.top);
                    self.mode = Mode::ClimbOver {
                        side,
                        top,
                        across,
                        window: Some((window, edge.bottom)),
                    };
                }
                let speed = env.walk_speed_dip.unwrap_or(DEFAULT_WALK_SPEED_DIP) * env.px_per_dip;
                self.y -= speed * CLIMB_SPEED_MUL * dt;
                if self.y <= top {
                    // 翻上去：站到頂端靠邊的地方，接著往前走過整個頂端（走到另一頭會掉下去 = 翻過去了）。
                    self.y = top;
                    self.x += side * env.pet_half_width;
                    self.riding = None;
                    self.facing_left = side < 0.0;
                    let secs = (across + env.pet_half_width) / speed + 2.0 * WALK_EASE_SECS;
                    self.set_mode(
                        Mode::Walk {
                            dir: side,
                            until: now + secs as f64,
                            speed_mul: 1.0,
                        },
                        now,
                    );
                }
            }
            Mode::Crouch { leap } => {
                self.stand(env, now);
                if matches!(self.mode, Mode::Crouch { .. }) && t >= LEAP_CROUCH_SECS {
                    let (vx, vy) = self.leap_velocity(leap, env);
                    self.riding = None;
                    self.grab = leap.grab;
                    self.miss_y = leap.miss.then_some(leap.y);
                    self.facing_left = vx < 0.0;
                    self.set_mode(Mode::Fall { vx, vy }, now);
                }
            }
            Mode::Slide { side, stop_y } => {
                self.x = if side < 0.0 {
                    env.wall_left
                } else {
                    env.wall_right
                };
                // 慢慢加速、到最快就維持，剩下的距離剛好夠慢慢停下來時開始減速。
                let (a, top) = (
                    SLIDE_ACCEL_DIP * env.px_per_dip,
                    SLIDE_MAX_DIP * env.px_per_dip,
                );
                let left = stop_y - self.y;
                let speed = (a * t).min(top).min((2.0 * a * left).sqrt());
                if left <= (speed * dt).max(0.5) {
                    self.y = stop_y;
                    // 停住、往牆壓低身體（預備動作），接著蹬牆跳下來。
                    self.set_mode(
                        Mode::Cling {
                            side,
                            until: now + LEAP_WINDUP_SECS as f64,
                        },
                        now,
                    );
                } else {
                    self.y += speed * dt;
                }
            }
            Mode::Cling { side, until } => {
                self.x = if side < 0.0 {
                    env.wall_left
                } else {
                    env.wall_right
                };
                if now >= until {
                    // 往外、往上跳下來。
                    let (vx, vy) = (
                        -side * LEAP_OUT_DIP * env.px_per_dip,
                        -LEAP_UP_DIP * env.px_per_dip,
                    );
                    self.facing_left = vx < 0.0;
                    // 從橫躺變回直立時，身體整個移進螢幕裡（不然起跳那一下有半隻在螢幕外）。
                    self.x = if side < 0.0 { env.min_x } else { env.max_x };
                    self.set_mode(Mode::Fall { vx, vy }, now);
                }
            }
        }
        self.track_turn(now);
        landed
    }

    /// 站在地上換方向時記下來，畫成轉身動作；在空中或被拎著時直接換。
    fn track_turn(&mut self, now: f64) {
        if self.facing_left == self.last_facing_left {
            return;
        }
        let grounded = matches!(
            self.mode,
            Mode::Idle { .. }
                | Mode::Dance { .. }
                | Mode::Walk { .. }
                | Mode::Look
                | Mode::Hop
                | Mode::Stretch
                | Mode::Doze
                | Mode::Yawn
                | Mode::Sit { .. }
                | Mode::Notify
                | Mode::Talk { .. }
                | Mode::Chase { .. }
                | Mode::Lured { .. }
                | Mode::Fetch { .. }
                | Mode::Script(_)
        );
        self.turn_from = grounded.then_some((self.last_facing_left, now));
        self.last_facing_left = self.facing_left;
    }

    pub fn pose(&self, now: f64) -> Pose {
        let t = (now - self.mode_start) as f32;
        let tau = std::f32::consts::TAU;
        let pi = std::f32::consts::PI;
        let mut pose = Pose {
            state: self.state(),
            scale_x: 1.0,
            scale_y: 1.0,
            rotation_deg: 0.0,
            pivot: Pivot::Feet,
            lift: 0.0,
            flip: self.facing_left,
            zzz: None,
            climb: None,
            tuck: 1.0,
            still: false,
            box_alpha: 0.0,
            clones: None,
        };
        match self.mode {
            Mode::Idle { .. } | Mode::Fetch { stepping: false } | Mode::Script(Act::Await) => {
                breathe(&mut pose, t, &IDLE_BREATH);
                pose.rotation_deg = self.lean;
                if t % BLINK_EVERY_SECS >= BLINK_EVERY_SECS - BLINK_SECS {
                    pose.state = states::BLINK;
                }
            }
            Mode::Spin => {
                // 原地轉兩圈：左右寬度跟著轉的角度變（看得到正面、側面、背面），順便小跳一下。
                let p = (t / SPIN_SECS).min(1.0);
                let turn = ease_in_out(p) * SPIN_TURNS;
                // 側面時不要薄成一條線（跟轉身一樣留一點厚度）。
                let c = (tau * turn).cos();
                pose.scale_x = c.signum() * c.abs().max(SPIN_MIN_WIDTH);
                pose.lift = -SPIN_HOP * (pi * p).sin();
            }
            Mode::Roll { dir } => {
                let p = (t / ROLL_SECS).min(1.0);
                let angle = 360.0 * ease_in_out(p);
                pose.pivot = Pivot::Center;
                pose.rotation_deg = dir * angle;
                pose.lift = -ROLL_LIFT * angle.to_radians().sin().abs();
                pose.flip = dir < 0.0;
            }
            Mode::Clones { .. } => {
                // 冒出來（從本尊身上彈出去）→ 各自蹦跳（左右錯開半拍）→ 縮回本尊身上淡掉。
                let merge_from = CLONE_SECS - CLONE_REST_SECS - CLONE_MERGE_SECS;
                let pop = ease_out_back((t / CLONE_POP_SECS).min(1.0));
                let merge = ((t - merge_from) / CLONE_MERGE_SECS).clamp(0.0, 1.0);
                let back = ease_in_out(merge);
                let hop = |phase: f32| {
                    let bounce = (pi * (t * CLONE_HOPS_PER_SEC + phase)).sin().abs();
                    -CLONE_HOP * bounce * (1.0 - back)
                };
                if t < CLONE_SECS - CLONE_REST_SECS {
                    pose.clones = Some(Clones {
                        offset: CLONE_OFFSET * pop * (1.0 - back),
                        lift: [hop(0.0), hop(0.5)],
                        scale: CLONE_SCALE * pop * (1.0 - 0.4 * back),
                        alpha: CLONE_ALPHA * (1.0 - back),
                    });
                }
            }
            Mode::Boxed { until } => {
                // 跳進去：跳起來再落進箱子沉下去；跳出來反過來。箱子剛冒出來時彈一下。
                let left = (until - now) as f32;
                let (hop, sink) = if t < BOX_HOP_SECS {
                    let q = t / BOX_HOP_SECS;
                    (q, q)
                } else if left < BOX_HOP_SECS {
                    let q = 1.0 - left / BOX_HOP_SECS;
                    (q, 1.0 - q)
                } else {
                    (0.0, 1.0)
                };
                if hop > 0.0 && hop < 1.0 {
                    pose.state = states::HOP;
                }
                pose.lift = -BOX_HOP_HEIGHT * (pi * hop).sin() + BOX_SINK * sink;
                pose.box_alpha = (t / BOX_POP_SECS).min(1.0);
            }
            Mode::Dance { .. } => {
                // 每一拍擺到一邊，擺到邊上時輕輕彈起來；剛開始的半拍慢慢擺開，不會突然一歪。
                let beat = pi * t * DANCE_BEATS_PER_SEC;
                let ease = (t * DANCE_BEATS_PER_SEC * 2.0).min(1.0);
                pose.rotation_deg = DANCE_SWAY_DEG * beat.sin() * ease;
                pose.lift = -DANCE_BOUNCE * beat.sin().abs() * ease;
            }
            Mode::Chase { .. } | Mode::Lured { .. } => {
                let step = STEPS_PER_SEC * CHASE_SPEED_MUL;
                pose.lift = -CHASE_STEP.lift * (pi * t * step).sin().abs();
                pose.rotation_deg = CHASE_STEP.sway_deg * (pi * t * step).sin();
            }
            Mode::Pounce { .. } => jump_pose(&mut pose, t / POUNCE.secs, &POUNCE),
            Mode::Crouch { .. } => {
                let s = (std::f32::consts::FRAC_PI_2 * (t / LEAP_CROUCH_SECS).min(1.0)).sin();
                pose.scale_y = 1.0 - LEAP_CROUCH_SQUASH * s;
                pose.scale_x = 1.0 + LEAP_CROUCH_SQUASH * WIDTH_PER_SQUASH * s;
            }
            Mode::Dizzy { .. } => {
                // 站不穩：以腳為軸左右大幅搖晃，快結束時慢慢站穩。
                let settle = (1.0
                    - (t / DIZZY_SECS - DIZZY_SETTLE_FROM) / (1.0 - DIZZY_SETTLE_FROM))
                    .clamp(0.0, 1.0);
                let sway = (std::f32::consts::TAU * DIZZY_SWAY_HZ * t).sin();
                pose.rotation_deg = DIZZY_SWAY_DEG * sway * settle;
                pose.scale_y = 1.0 - DIZZY_SQUASH * sway.abs() * settle;
                pose.lift = -DIZZY_LIFT
                    * (std::f32::consts::TAU * DIZZY_SWAY_HZ * 2.0 * t)
                        .sin()
                        .abs()
                    * settle;
            }
            Mode::Fetch { stepping: true } | Mode::Script(Act::Approach { .. }) => {
                let step = STEPS_PER_SEC * FETCH_SPEED_MUL;
                pose.lift = -FETCH_STEP.lift * (pi * t * step).sin().abs();
                pose.rotation_deg = FETCH_STEP.sway_deg * (pi * t * step).sin();
            }
            Mode::Script(Act::Sniff { .. }) => {
                // 低頭往前湊，鼻子一抽一抽。
                let sniff = (tau * t * SNIFF_HZ).sin().abs();
                let lean = SNIFF_LEAN_DEG + SNIFF_BOB_DEG * sniff;
                pose.rotation_deg = if pose.flip { -lean } else { lean };
                pose.scale_y = 1.0 - SNIFF_SQUASH * sniff;
            }
            Mode::Eat => {
                // 一口一口咬：身體一壓一壓。不往前傾 —— 點心叼在嘴邊（`Pet::eating`），傾斜會讓嘴離開點心。
                let bite = (pi * t * EAT_BITES_PER_SEC).sin().abs();
                pose.scale_y = 1.0 - EAT_SQUASH.1 * bite;
                pose.scale_x = 1.0 + EAT_SQUASH.0 * bite;
            }
            Mode::Talk { .. } => {
                // 講話：身體隨著說話節奏輕輕一上一下。
                let b = (pi * t * TALK_BOB_HZ).sin().abs();
                pose.scale_y = 1.0 + TALK_BOB * b;
                pose.scale_x = 1.0 - TALK_BOB * TALK_WIDTH_PER_BOB * b;
                pose.rotation_deg = self.lean;
            }
            Mode::Sit { .. } => {
                // 坐著呼吸比站著慢。
                breathe(&mut pose, t, &SIT_BREATH);
            }
            Mode::Yawn => {
                // 嘴巴張開時身體往上伸一點，結束時落回來。
                let s = (pi * (t / YAWN_SECS).min(1.0)).sin();
                pose.scale_y = 1.0 + YAWN_STRETCH.1 * s;
                pose.scale_x = 1.0 - YAWN_STRETCH.0 * s;
            }
            Mode::Walk {
                speed_mul, until, ..
            } => {
                let step = STEPS_PER_SEC * speed_mul.max(1.0);
                let gait = if speed_mul >= RUN_SPEED_MUL {
                    RUN_STEP
                } else {
                    WALK_STEP
                };
                // 起步、停步時步伐也跟著變小（緩入緩出）。
                let ease = walk_ease(t, (until - now) as f32);
                pose.lift = -gait.lift * ease * (pi * t * step).sin().abs();
                pose.rotation_deg = gait.sway_deg * ease * (pi * t * step).sin();
            }
            Mode::Drag => {
                pose.pivot = Pivot::Top;
                pose.rotation_deg = self.drag_angle;
                (pose.scale_x, pose.scale_y) = DRAG_SCALE;
            }
            Mode::Fall { vx, .. } => {
                (pose.scale_x, pose.scale_y) = FALL_SCALE;
                pose.rotation_deg = (vx * TUMBLE_DEG_PER_SPEED / self.px_per_dip_hint)
                    .clamp(-MAX_TUMBLE_DEG, MAX_TUMBLE_DEG);
            }
            Mode::Land => {
                // 阻尼彈簧：一落地壓到最扁，接著彈過頭一點點，再停穩（跟隨動作）。
                let decay = (-LAND_DECAY * t).exp();
                let squash = LAND_SQUASH * decay * (tau * LAND_SPRING_HZ * t).cos();
                pose.scale_y = 1.0 - squash;
                pose.scale_x = 1.0 + squash * WIDTH_PER_SQUASH;
            }
            Mode::Happy => jump_pose(&mut pose, t / HAPPY.secs, &HAPPY),
            Mode::Hop => jump_pose(&mut pose, t / HOP.secs, &HOP),
            Mode::Look => {
                pose.rotation_deg = if pose.flip { -LEAN_DEG } else { LEAN_DEG };
            }
            Mode::Stretch => {
                // 先往下蹲、再往上伸長、最後彈回來。
                let p = (t / STRETCH_SECS).min(1.0);
                let s = if p < STRETCH_CROUCH {
                    -(pi * p / STRETCH_CROUCH).sin() * STRETCH_CROUCH_DEPTH
                } else {
                    (pi * (p - STRETCH_CROUCH) / (1.0 - STRETCH_CROUCH)).sin()
                };
                pose.scale_y = 1.0 + STRETCH.1 * s;
                pose.scale_x = 1.0 - STRETCH.0 * s;
            }
            Mode::Doze => {
                // 打瞌睡：頭慢慢往前點一下（前半段），後半段不動。
                let nod = (pi * t / (DOZE_SECS / 2.0)).sin().max(0.0);
                pose.rotation_deg = if pose.flip {
                    -DOZE_NOD_DEG
                } else {
                    DOZE_NOD_DEG
                } * nod;
                pose.scale_y = 1.0 - DOZE_SQUASH * nod;
            }
            Mode::Petted => {
                let p = (t / PETTED_SECS).min(1.0);
                let fade = 1.0 - p;
                pose.rotation_deg = PETTED_SWAY_DEG * (tau * t * PETTED_SWAY_HZ).sin() * fade;
                pose.scale_y = 1.0 + PETTED_STRETCH * (tau * t * PETTED_SWAY_HZ).cos().abs() * fade;
                pose.lift = -PETTED_LIFT * (tau * t * PETTED_SWAY_HZ).sin().abs() * fade;
            }
            Mode::Sleep => {
                breathe(&mut pose, t, &SLEEP_BREATH);
                pose.zzz = Some(t);
            }
            Mode::Notify => {
                // 跳幾下、停一下，重複；每一下都有蹲、跳、落地。
                let cycle = (t / NOTIFY_CYCLE_SECS).fract();
                if cycle < NOTIFY_JUMPS / NOTIFY_BEATS {
                    jump_pose(&mut pose, (cycle * NOTIFY_BEATS).fract(), &NOTIFY);
                }
            }
            Mode::Climb { side, .. } | Mode::ClimbOver { side, .. } => {
                pose.climb = Some(side);
                pose.lift = -CLIMB_STEP_AWAY * (pi * t * STEPS_PER_SEC).sin().abs();
            }
            Mode::Cling { side, until } => {
                pose.climb = Some(side);
                pose.still = true;
                // 跳下來前先往牆壓低身體（預備動作）。
                let windup = (1.0 - (until - now) as f32 / LEAP_WINDUP_SECS).clamp(0.0, 1.0);
                pose.scale_y = 1.0 - LEAP_WINDUP_SQUASH * windup * windup;
                pose.tuck = 1.0 - windup * windup;
            }
            Mode::Slide { side, .. } => {
                // 貼著牆滑：抓著牆的那一格不動。
                pose.climb = Some(side);
                pose.still = true;
            }
        }
        if let Some((old_left, start)) = self.turn_from {
            let p = ((now - start) as f32 / TURN_SECS).clamp(0.0, 1.0);
            if p < 1.0 && pose.climb.is_none() {
                // 先壓窄、到一半換面、再撐回來。
                pose.flip = if p < 0.5 { old_left } else { self.facing_left };
                pose.scale_x *= (pi * p).cos().abs().max(TURN_MIN_WIDTH);
            }
        }
        pose
    }

    fn may_climb(&mut self, env: &Env) -> bool {
        let chance = match env.activity {
            Activity::Calm => 0.0,
            Activity::Normal => CLIMB_CHANCE,
            Activity::Lively => CLIMB_CHANCE_LIVELY,
        };
        // 只在地面上的螢幕邊爬（站在視窗上走到邊是掉下去）。
        (self.y - env.ground_y).abs() < 1.0 && self.rand01() < chance
    }

    /// 這一格要亮的那段看不見的牆。
    /// 這一格要亮的那幾段看不見的牆：每段碰著的都亮（貼著角落時側邊和底部一起亮）。
    pub fn glows(&self, env: &Env, now: f64) -> Vec<Glow> {
        let mut out = Vec::new();
        let (h, hw) = (env.pet_height, env.pet_half_width);
        let wall_mid = self.y - hw;
        let invisible_side = |side: f32| {
            if side < 0.0 {
                env.invisible_walls.0
            } else {
                env.invisible_walls.1
            }
        };
        match self.mode {
            Mode::ClimbOver { window: None, .. } => out.push(Glow::Wall {
                x: self.x,
                y: wall_mid,
            }),
            Mode::Climb { side, .. } | Mode::Cling { side, .. } | Mode::Slide { side, .. } => {
                if invisible_side(side) {
                    out.push(Glow::Wall {
                        x: self.x,
                        y: wall_mid,
                    });
                }
                // 爬到頭頂碰到活動範圍的頂：頂上那一段（橫的）也亮。
                if env.invisible_ceiling && self.y - h <= env.ceiling + BLOCK_TOUCH_PX {
                    out.push(Glow::Floor {
                        x: self.x - side * hw,
                        y: env.ceiling,
                    });
                }
            }
            Mode::Drag | Mode::Fall { .. } | Mode::ClimbOver { .. } => {}
            _ => {
                let body_mid = self.y - h / 2.0;
                if env.invisible_walls.0 && self.x <= env.min_x + BLOCK_TOUCH_PX {
                    out.push(Glow::Wall {
                        x: env.wall_left,
                        y: body_mid,
                    });
                }
                if env.invisible_walls.1 && self.x >= env.max_x - BLOCK_TOUCH_PX {
                    out.push(Glow::Wall {
                        x: env.wall_right,
                        y: body_mid,
                    });
                }
                let on_block = env.blocks.iter().any(|b| {
                    (self.y - b.top).abs() < 1.0 && self.x + hw > b.left && self.x - hw < b.right
                });
                if on_block || (env.invisible_floor && (self.y - env.ground_y).abs() < 1.0) {
                    out.push(Glow::Floor {
                        x: self.x,
                        y: self.y,
                    });
                }
            }
        }
        // 剛撞到的那段還在淡出；跟上面同一條線的不重複畫（疊起來會變亮）。
        if let Some((g, t)) = self.bump
            && now - t < BUMP_GLOW_SECS
            && !out.iter().any(|o| o.same_line(&g))
        {
            out.push(g);
        }
        out
    }

    /// 身體站在 `(x, y)` 時會碰到的禁止範圍。
    fn block_at(&self, x: f32, y: f32, env: &Env) -> Option<Rect> {
        let (hw, h, e) = (env.pet_half_width, env.pet_height, BLOCK_TOUCH_PX);
        env.blocks.iter().copied().find(|b| {
            x + hw > b.left + e && x - hw < b.right - e && y > b.top + e && y - h < b.bottom - e
        })
    }

    /// 從 `prev_x` 走到現在的位置，是不是剛走進某個禁止範圍（本來就在裡面的不算，讓牠走得出來）。
    fn entering_block(&self, prev_x: f32, env: &Env) -> Option<Rect> {
        if self.block_at(prev_x, self.y, env).is_some() {
            return None;
        }
        self.block_at(self.x, self.y, env)
    }

    /// 水平移動到 `x`；會走進禁止範圍就不動，回傳 `false`。
    fn slide_to(&mut self, x: f32, env: &Env) -> bool {
        let prev_x = self.x;
        self.x = x;
        if self.entering_block(prev_x, env).is_some() {
            self.x = prev_x;
            return false;
        }
        true
    }

    /// 往 `dir` 走進了禁止範圍 `b`：貼著它的邊往上爬。頂端上方留不下一個身高就爬不過去，回傳 `false`。
    fn start_climb_over(&mut self, b: Rect, dir: f32, env: &Env, now: f64) -> bool {
        if b.top - env.pet_height < env.ceiling {
            return false;
        }
        let side = dir.signum();
        // 另一頭貼著螢幕邊、翻過去也下不來：當成牆。不然爬上去就被一路送到最遠那頭，
        // 往回走下來時卻只落在入口旁邊，下次往這邊走又被送回去，最後老是待在範圍頂上。
        let lands = if side > 0.0 {
            b.right + env.pet_half_width <= env.max_x
        } else {
            b.left - env.pet_half_width >= env.min_x
        };
        if !lands {
            return false;
        }
        self.x = if side > 0.0 { b.left } else { b.right };
        self.riding = None;
        self.set_mode(
            Mode::ClimbOver {
                side,
                top: b.top,
                across: b.right - b.left,
                window: None,
            },
            now,
        );
        true
    }

    /// 貼上視窗的側邊往上爬，翻上去後往前走 `across` 遠。
    fn climb_window(&mut self, edge: WindowSide, side: f32, across: f32, now: f64) {
        self.x = edge.x;
        self.riding = None;
        self.grab = None;
        self.set_mode(
            Mode::ClimbOver {
                side,
                top: edge.top,
                across,
                window: Some((edge.window, edge.bottom)),
            },
            now,
        );
    }

    /// 離開正在爬的側邊（接著要掉下去、飛出去）：爬的時候身體在邊的外側，從那裡開始才不會橫移一截。
    fn let_go(&mut self, side: f32, env: &Env) {
        self.x = (self.x - side * env.pet_half_width).clamp(env.min_x, env.max_x);
    }

    /// 牠站著或爬著的視窗被人來回狂甩：抓不住了，往甩的方向飛出去、落地後頭暈。回傳 `true` = 飛出去了。
    fn shake_off(&mut self, env: &Env, now: f64) -> bool {
        // 照劇本走的時候不打斷。
        let held = self.held_window().filter(|_| !self.script);
        let Some(p) = held.and_then(|w| env.platforms.iter().find(|p| p.window == w)) else {
            self.window_shake.reset();
            return false;
        };
        let step = env.pet_height * SHAKE_OFF_STEP_HEIGHTS;
        let at = (p.window_left, p.y);
        if !self
            .window_shake
            .moved_to(at, (1.0, 1.0), step, SHAKE_OFF_REVERSALS, now)
        {
            return false;
        }
        if let Mode::ClimbOver { side, .. } = self.mode {
            self.let_go(side, env);
        }
        self.riding = None;
        self.shaken_off = held;
        self.dizzy_pending = true;
        self.happen(Happening::Thrown {
            speed_dip: DIZZY_THROW_SPEED_DIP,
        });
        let (dx, dy) = self.window_shake.dir;
        let g = GRAVITY_DIP * env.px_per_dip;
        self.set_mode(
            Mode::Fall {
                vx: dx / dx.hypot(dy) * DIZZY_THROW_SPEED_DIP * env.px_per_dip,
                vy: -(2.0 * g * SHAKE_OFF_HOP_HEIGHTS * env.pet_height).sqrt(),
            },
            now,
        );
        true
    }

    /// 從 `prev_x` 走到現在的位置（地面或某個視窗頂上），剛好走到另一個比較高的視窗的側邊、而且是朝它走：
    /// 偶爾沿著它爬上去。一個視窗爬到另一個視窗、從地面爬上視窗都是這條。
    fn climb_window_edge(&mut self, prev_x: f32, dir: f32, env: &Env, now: f64) -> bool {
        let chance = match env.activity {
            Activity::Calm => return false,
            Activity::Normal => WINDOW_CLIMB_CHANCE,
            Activity::Lively => WINDOW_CLIMB_CHANCE_LIVELY,
        };
        let h = env.pet_height;
        let crossed = |edge: f32| (prev_x - edge) * (self.x - edge) <= 0.0 && prev_x != self.x;
        let standing_on = self.riding.map(|(w, _)| w);
        let edge = env.platforms.iter().find_map(|p| {
            // 頂端要比腳下高出一個身高（太矮的跨過去就好），上面也要有地方站。
            if Some(p.window) == standing_on || p.y > self.y - h || p.y - h < env.ceiling {
                return None;
            }
            let edge = p.side(dir, env)?;
            (edge.in_reach(self.y, env) && crossed(edge.x)).then_some((edge, p.right - p.left))
        });
        let Some((edge, width)) = edge else {
            return false;
        };
        if self.block_at(edge.x, self.y, env).is_some() || self.rand01() >= chance {
            return false;
        }
        // 翻上去後走一小段停下來（不會一路走到另一頭掉下去）。
        let across =
            (width - env.pet_half_width * 2.0).max(0.0) * self.rand_range(WINDOW_TOP_WALK_FRACTION);
        self.climb_window(edge, dir.signum(), across, now);
        true
    }

    /// 站在某個平台上往 `dir` 走，這一步跨出了它的邊緣：看前面有什麼決定跳、停下來看、還是照樣走下去掉落
    /// （規則見 `STEP_OVER_GAP_WIDTHS` 那組常數）。回傳 `true` = 換了動作。
    fn at_platform_edge(&mut self, prev_x: f32, dir: f32, env: &Env, now: f64) -> bool {
        let Some(here) = env.platforms.iter().find(|p| {
            (p.y - self.y).abs() <= PLATFORM_SNAP_PX && prev_x >= p.left && prev_x <= p.right
        }) else {
            return false;
        };
        let edge = if dir > 0.0 { here.right } else { here.left };
        if (self.x - edge) * dir <= 0.0 || self.small_gap_y(self.x, self.y, env).is_some() {
            return false;
        }
        let (h, hw) = (env.pet_height, env.pet_half_width);
        let width = 2.0 * hw;
        // 前面的平台：要往前伸出邊緣至少半個身寬（站得下）；縫 = 離邊緣多遠（重疊的算 0）。最近的優先，一樣近挑高的。
        let ahead = env
            .platforms
            .iter()
            .filter(|p| !std::ptr::eq(*p, here))
            .filter_map(|p| {
                let (near, far) = if dir > 0.0 {
                    (p.left, p.right)
                } else {
                    (-p.right, -p.left)
                };
                (far > edge * dir + hw).then(|| (p, (near - edge * dir).max(0.0)))
            })
            .filter(|(_, gap)| *gap <= LEAP_LOOK_WIDTHS * width)
            .min_by(|(a, ga), (b, gb)| ga.total_cmp(gb).then(a.y.total_cmp(&b.y)));
        let Some((target, gap)) = ahead else {
            return false;
        };
        let (target, gap) = (*target, gap);
        let rise = self.y - target.y;
        let near = if dir > 0.0 {
            target.left.max(edge)
        } else {
            target.right.min(edge)
        };
        let reach = LEAP_REACH_WIDTHS * width;
        let leap = if gap > reach {
            if gap > LEAP_TRY_WIDTHS * width
                || rise > LEAP_UP_HEIGHTS * h
                || self.rand01() >= LEAP_TRY_FAR_CHANCE
            {
                // 太遠：停在邊緣探頭看看。
                self.x = prev_x;
                self.emote(Emote::Question);
                self.look_origin_left = dir < 0.0;
                self.facing_left = dir < 0.0;
                self.set_mode(Mode::Look, now);
                return true;
            }
            // 只差一點：用力跳，最後還是差一點點搆到邊緣。
            let x = near - dir * hw * LEAP_MISS_HALF_WIDTHS;
            Leap {
                x,
                y: target.y,
                apex_y: self.y.min(target.y) - LEAP_APEX_HEIGHTS * h,
                grab: None,
                miss: true,
            }
        } else if rise <= LEAP_UP_HEIGHTS * h {
            let x = (near + dir * hw * LEAP_LAND_INSET_HALF_WIDTHS)
                .clamp(target.left, target.right)
                .clamp(env.min_x, env.max_x);
            Leap {
                x,
                y: target.y,
                apex_y: self.y.min(target.y) - LEAP_APEX_HEIGHTS * h,
                grab: None,
                miss: false,
            }
        } else {
            // 對面高很多：跳過去抓住側邊。側邊要真的是視窗的邊、在前面（不是在頭頂上）、露出來的那截往下伸到搆得到的地方，頂上也要站得下。
            let Some(side) = target.side(dir, env).filter(|s| s.in_reach(self.y, env)) else {
                return false;
            };
            if (side.x - edge) * dir < 0.0 || target.y - h < env.ceiling {
                return false;
            }
            let grab_y = (self.y - LEAP_UP_HEIGHTS * h).clamp(target.y, side.reach);
            let across = (target.right - target.left - width).max(0.0)
                * self.rand_range(WINDOW_TOP_WALK_FRACTION);
            Leap {
                x: side.x,
                y: grab_y,
                apex_y: grab_y,
                grab: Some(Grab {
                    window: target.window,
                    side: dir,
                    across,
                }),
                miss: false,
            }
        };
        self.x = prev_x;
        self.facing_left = dir < 0.0;
        self.set_mode(Mode::Crouch { leap }, now);
        true
    }

    /// 起跳的初速：先爬升到 `apex_y`、再落到 `(x, y)`（抓側邊的在最高點就碰到）。
    /// 掉落時水平速度每秒衰減 `AIR_DRAG`，初速要先補回來，落點才會準。
    fn leap_velocity(&self, leap: Leap, env: &Env) -> (f32, f32) {
        let g = GRAVITY_DIP * env.px_per_dip;
        let rise = (self.y - leap.apex_y).max(1.0);
        let vy = -(2.0 * g * rise).sqrt();
        let up_secs = -vy / g;
        let secs = if leap.grab.is_some() {
            up_secs
        } else {
            up_secs + (2.0 * (leap.y - leap.apex_y).max(0.0) / g).sqrt()
        };
        let drag_kept = (1.0 - (-AIR_DRAG * secs).exp()) / AIR_DRAG;
        ((leap.x - self.x) / drag_kept, vy)
    }

    /// 腳底在兩個差不多高的平台中間的細縫上（比 `STEP_OVER_GAP_WIDTHS` 個身寬窄）：身體跨得過去，回傳要站的高度。
    fn small_gap_y(&self, x: f32, y: f32, env: &Env) -> Option<f32> {
        let max_gap = STEP_OVER_GAP_WIDTHS * 2.0 * env.pet_half_width;
        let level = |p: &&Platform| (p.y - y).abs() <= PLATFORM_SNAP_PX;
        let left = env
            .platforms
            .iter()
            .filter(level)
            .filter(|p| p.right <= x && x - p.right <= max_gap);
        left.flat_map(|a| {
            env.platforms
                .iter()
                .filter(level)
                .filter(move |b| b.left >= x && b.left - a.right <= max_gap)
                .map(move |_| a.y)
        })
        .next()
    }

    /// 被放進禁止範圍裡：往比較近的那一邊走出去。
    fn walk_out_of(&mut self, b: Rect, env: &Env, now: f64) {
        let (to_left, to_right) = (self.x - b.left, b.right - self.x);
        let (dir, dist) = if to_left <= to_right {
            (-1.0, to_left)
        } else {
            (1.0, to_right)
        };
        let speed = env.walk_speed_dip.unwrap_or(DEFAULT_WALK_SPEED_DIP) * env.px_per_dip;
        let secs = (dist + env.pet_half_width) / speed + 2.0 * WALK_EASE_SECS;
        self.facing_left = dir < 0.0;
        self.set_mode(
            Mode::Walk {
                dir,
                until: now + secs as f64,
                speed_mul: 1.0,
            },
            now,
        );
    }

    /// 動畫預覽工具用：直接開始某個動作（平常這些是隨機或由輸入觸發的）。
    pub fn start_demo(&mut self, demo: Demo, now: f64, env: &Env) {
        match demo {
            Demo::Hop => {
                self.emote(Emote::Note);
                self.set_mode(Mode::Hop, now);
            }
            Demo::Look => {
                self.emote(Emote::Question);
                self.look_origin_left = self.facing_left;
                self.set_mode(Mode::Look, now);
            }
            Demo::Stretch => self.set_mode(Mode::Stretch, now),
            Demo::Doze => self.set_mode(Mode::Doze, now),
            Demo::Petted => {
                self.emote(Emote::Hearts);
                self.set_mode(Mode::Petted, now);
            }
            Demo::Walk { secs } => self.set_mode(
                Mode::Walk {
                    dir: 1.0,
                    until: now + secs as f64,
                    speed_mul: 1.0,
                },
                now,
            ),
            Demo::ClimbLeft => self.start_climb(-1.0, env, now),
            Demo::Sleep => self.set_mode(Mode::Sleep, now),
            Demo::Sit => self.set_mode(
                Mode::Sit {
                    until: now + SIT_SECS.0 as f64,
                },
                now,
            ),
            Demo::Yawn => self.set_mode(Mode::Yawn, now),
            Demo::Talk => self.set_mode(Mode::Talk { until: now + 3.0 }, now),
            Demo::Dizzy => {
                self.emote(Emote::Dizzy);
                self.set_mode(Mode::Dizzy { respun: false }, now);
            }
            Demo::Spin => self.set_mode(Mode::Spin, now),
            Demo::Roll => self.set_mode(Mode::Roll { dir: 1.0 }, now),
        }
    }

    fn start_climb(&mut self, side: f32, env: &Env, now: f64) {
        let lowest = env.ground_y - env.pet_height * CLIMB_RISE_HEIGHTS.0;
        // 頂端要留一個身高（轉 90 度後桌寵的寬度在牆上往上長）。螢幕太矮就爬到能爬的最高。
        let highest = (env.ceiling + env.pet_height)
            .max(env.ground_y - env.pet_height * CLIMB_RISE_HEIGHTS.1);
        let lowest = lowest.max(highest);
        let target_y = highest + (lowest - highest) * self.rand01();
        self.climb_wall(side, target_y, env, now);
    }

    /// 沿著螢幕邊爬到 `target_y`。
    fn climb_wall(&mut self, side: f32, target_y: f32, env: &Env, now: f64) {
        self.x = if side < 0.0 {
            env.wall_left
        } else {
            env.wall_right
        };
        self.riding = None;
        self.set_mode(Mode::Climb { side, target_y }, now);
    }

    /// 往 `dir` 再走 `dist` 遠，會不會走到滑鼠底下。
    fn cursor_in_way(&self, dir: f32, dist: f32, env: &Env) -> bool {
        let h = env.pet_height;
        env.cursor.is_some_and(|(cx, cy)| {
            let ahead = (cx - self.x) * dir;
            ahead > 0.0
                && ahead <= env.pet_half_width + h * CURSOR_GAP_HEIGHTS + dist
                && cy <= self.y
                && cy >= self.y - h * CURSOR_IN_WAY_HEIGHTS
        })
    }

    /// 隨機挑一邊走 `dist` 遠；那一邊有滑鼠就走另一邊。
    fn pick_dir(&mut self, dist: f32, env: &Env) -> f32 {
        let dir = if self.rand01() < 0.5 { -1.0 } else { 1.0 };
        if self.cursor_in_way(dir, dist, env) {
            -dir
        } else {
            dir
        }
    }

    /// 滑鼠靠近時轉頭看它、身體微微往那邊傾。
    fn look_at_cursor(&mut self, env: &Env) {
        let target = match env.cursor {
            Some((cx, cy))
                if (cx - self.x).abs() < env.pet_height * LOOK_AT_CURSOR_HEIGHTS
                    && (cy - self.y).abs() < env.pet_height * LOOK_AT_CURSOR_HEIGHTS =>
            {
                // 滑鼠就在正上方時不要左右亂轉。
                if (cx - self.x).abs() > env.pet_height * 0.15 {
                    self.facing_left = cx < self.x;
                }
                if self.facing_left {
                    -LEAN_DEG
                } else {
                    LEAN_DEG
                }
            }
            _ => 0.0,
        };
        self.lean += (target - self.lean) * 0.15;
    }

    /// 有人拿滑鼠在牠旁邊用力左右晃（像拿逗貓棒）：牠正閒著、不是安靜模式就要撲過去；
    /// 在牆邊（螢幕邊、視窗側邊）輕輕晃就跑過去爬上去。回傳要換成的動作。
    fn teased(&mut self, env: &Env, now: f64) -> Option<Mode> {
        let h = env.pet_height;
        let idle = env.activity != Activity::Calm
            && matches!(
                self.mode,
                Mode::Idle { .. }
                    | Mode::Dance { .. }
                    | Mode::Walk { .. }
                    | Mode::Look
                    | Mode::Sit { .. }
                    | Mode::Stretch
                    | Mode::Yawn
                    | Mode::Hop
                    | Mode::Talk { .. }
            );
        let cursor = env.cursor.filter(|_| idle);
        if let Some((c, lure)) = cursor.and_then(|c| Some((c, self.lure_at(c, env)?))) {
            // 牆是直的：上下晃也算。
            let step = h * LURE_STEP_HEIGHTS;
            if self
                .lure_shake
                .moved_to(c, (1.0, 1.0), step, LURE_REVERSALS, now)
            {
                return Some(Mode::Lured { lure });
            }
        } else {
            self.lure_shake.reset();
        }
        // 滑鼠在牆邊時也照數：在視窗側邊附近用力晃，每一下都會穿過牆邊那一小塊。
        let beside = cursor.filter(|c| {
            (c.0 - self.x).abs() > env.pet_half_width
                && self.cursor_reachable(*c, env, h * TEASE_NOTICE_HEIGHTS)
        });
        let Some(c) = beside else {
            self.tease.reset();
            return None;
        };
        // 地上只看左右晃。
        let step = h * TEASE_STEP_HEIGHTS;
        self.tease
            .moved_to(c, (1.0, 0.0), step, TEASE_REVERSALS, now)
            .then_some(Mode::Chase {
                until: now + CHASE_SECS as f64,
                critter: false,
            })
    }

    /// 滑鼠 `(cx, cy)` 貼著一條牠爬得上去的邊：螢幕邊（只從地面爬、滑鼠比牠爬得到的最低點高），
    /// 或視窗側邊（規則跟自己走過去爬一樣，見 `climb_window_edge`）。都要在 `TEASE_NOTICE_HEIGHTS` 以內。
    fn lure_at(&self, (cx, cy): (f32, f32), env: &Env) -> Option<Lure> {
        let h = env.pet_height;
        let (notice, near) = (h * TEASE_NOTICE_HEIGHTS, h * LURE_EDGE_HEIGHTS);
        let (lo, hi) = walk_bounds(env);
        let on_ground = (self.y - env.ground_y).abs() < 1.0;
        let screen = [(-1.0, env.wall_left, lo), (1.0, env.wall_right, hi)]
            .into_iter()
            .find_map(|(side, wall, stop)| {
                (on_ground
                    && (cx - wall).abs() <= near
                    && cy < self.y - h * CLIMB_MIN_RISE_HEIGHTS
                    && (stop - self.x).abs() <= notice)
                    .then_some(Lure::Screen { side, y: cy })
            });
        let standing_on = self.riding.map(|(w, _)| w);
        screen.or_else(|| {
            env.platforms.iter().find_map(|p| {
                if Some(p.window) == standing_on || p.y > self.y - h || p.y - h < env.ceiling {
                    return None;
                }
                [1.0, -1.0].into_iter().find_map(|dir| {
                    let edge = p.side(dir, env)?;
                    ((edge.x - self.x) * dir > 0.0
                        && (edge.x - self.x).abs() <= notice
                        && edge.in_reach(self.y, env)
                        && self.block_at(edge.x, self.y, env).is_none()
                        && (cx - edge.x).abs() <= near
                        && cy >= p.y - near
                        && cy <= edge.reach.min(self.y))
                    .then_some(Lure::Window {
                        window: p.window,
                        dir,
                    })
                })
            })
        })
    }

    /// 有人把點心或球拿起來重丟：之前搆不到放棄了也不再賭氣，看到就去拿。
    pub fn item_tossed(&mut self) {
        self.ignore_item_until = f64::NEG_INFINITY;
    }

    /// 有想要的東西、牠正閒著（不在睡覺、沒被拎著、沒在做別的事）就去拿。
    fn give_up_chase(&mut self, critter: bool, now: f64) {
        if critter {
            self.ignore_critter_until = now + CRITTER_GIVE_UP_SECS;
        }
        self.emote(Emote::Question);
        self.set_idle(now);
    }

    /// 有小蟲飛來、牠閒著：去追（「安靜」與專注時待在原地，不追）。
    fn notices_critter(&self, env: &Env, now: f64) -> bool {
        env.critter.is_some()
            && env.activity != Activity::Calm
            && now >= self.ignore_critter_until
            && matches!(
                self.mode,
                Mode::Idle { .. }
                    | Mode::Dance { .. }
                    | Mode::Walk { .. }
                    | Mode::Sit { .. }
                    | Mode::Look
                    | Mode::Stretch
                    | Mode::Yawn
                    | Mode::Hop
                    | Mode::Talk { .. }
            )
    }

    fn notices_item(&self, env: &Env, now: f64) -> bool {
        env.item.is_some_and(|i| i.wanted)
            && now >= self.ignore_item_until
            && matches!(
                self.mode,
                Mode::Idle { .. }
                    | Mode::Dance { .. }
                    | Mode::Walk { .. }
                    | Mode::Sit { .. }
                    | Mode::Look
                    | Mode::Stretch
                    | Mode::Yawn
                    | Mode::Doze
                    | Mode::Talk { .. }
            )
    }

    /// 跑去拿東西：同一層就跑過去（東西還在空中就跑到它底下等）；搆到了點心就吃、球就踢；
    /// 東西落在別層、或中間過不去（禁止範圍、這一層走到底），馬上放棄 —— 等也等不到，只會原地踏步。
    fn fetch(&mut self, dt: f32, env: &Env, now: f64) {
        let Some(item) = env.item.filter(|i| i.wanted) else {
            self.set_idle(now);
            return;
        };
        let h = env.pet_height;
        let dx = item.x - self.x;
        let same_level = (item.y - self.y).abs() < h * FETCH_SAME_LEVEL_HEIGHTS;
        let reach = h * FETCH_REACH_HEIGHTS;
        if dx.abs() > 1.0 {
            self.facing_left = dx < 0.0;
        }
        if same_level && item.grounded && dx.abs() <= reach {
            if item.food {
                self.eat_secs = if item.meal { MEAL_EAT_SECS } else { EAT_SECS };
                self.chewing_files = false;
                self.set_mode(Mode::Eat, now);
            } else {
                let dir = if dx.abs() > 1.0 {
                    dx.signum()
                } else if self.facing_left {
                    -1.0
                } else {
                    1.0
                };
                self.happen(Happening::Kicked { dir });
                self.emote(Emote::Note);
                self.set_mode(Mode::Hop, now);
            }
            return;
        }
        let mut stepping = false;
        if (same_level || !item.grounded) && dx.abs() > reach * 0.5 {
            let speed = env.walk_speed_dip.unwrap_or(DEFAULT_WALK_SPEED_DIP)
                * env.px_per_dip
                * FETCH_SPEED_MUL;
            let (lo, hi) = walk_bounds(env);
            let at_edge = if dx < 0.0 { self.x <= lo } else { self.x >= hi };
            stepping = !at_edge
                && self.slide_to(
                    (self.x + dx.signum() * (speed * dt).min(dx.abs())).clamp(lo, hi),
                    env,
                );
        }
        if !stepping && item.grounded {
            self.happen(Happening::GaveUp { food: item.food });
            self.emote(Emote::Question);
            self.ignore_item_until = now + FETCH_IGNORE_SECS;
            self.set_idle(now);
            return;
        }
        // 只換走路／站著等的樣子，不重算這個模式開始的時間。
        self.mode = Mode::Fetch { stepping };
    }

    fn run_act(&mut self, act: Act, t: f32, dt: f32, env: &Env, now: f64) {
        let done = Mode::Script(Act::Await);
        match act {
            Act::Await => {
                if self.script_watch {
                    self.look_at_cursor(env);
                }
            }
            Act::Approach { x } => {
                let dx = x - self.x;
                if dx.abs() <= 1.0 {
                    self.mode = done;
                    return;
                }
                self.facing_left = dx < 0.0;
                let speed = env.walk_speed_dip.unwrap_or(DEFAULT_WALK_SPEED_DIP)
                    * env.px_per_dip
                    * FETCH_SPEED_MUL;
                let (lo, hi) = walk_bounds(env);
                let next = (self.x + dx.signum() * (speed * dt).min(dx.abs())).clamp(lo, hi);
                if next == self.x || !self.slide_to(next, env) {
                    // 過不去（走到這一層的邊、隔著禁止範圍）：停在這裡，劇本照樣往下走。
                    self.mode = done;
                }
            }
            Act::Sniff { secs } => {
                if t >= secs {
                    self.set_mode(done, now);
                }
            }
        }
    }

    /// 正在吃點心：吃到哪裡（0～1）。點心這段時間叼在嘴邊、一口一口變小。嚼檔案時不算（嘴邊沒有點心）。
    pub fn eating(&self, now: f64) -> Option<f32> {
        (matches!(self.mode, Mode::Eat) && !self.chewing_files)
            .then(|| ((now - self.mode_start) as f32 / self.eat_secs).clamp(0.0, 1.0))
    }

    /// 嚼拖給牠的檔案：跟吃點心同一個動作，嚼完開心一下。只有閒著（站著、坐著、走著、看著框）時才嚼，
    /// 被拎著、在睡覺、正在嚼的就照舊。
    pub fn chew(&mut self, now: f64) {
        if matches!(
            self.mode,
            Mode::Idle { .. }
                | Mode::Sit { .. }
                | Mode::Look
                | Mode::Walk { .. }
                | Mode::Notify
                | Mode::Talk { .. }
                | Mode::Dance { .. }
        ) {
            self.eat_secs = EAT_SECS;
            self.chewing_files = true;
            self.set_mode(Mode::Eat, now);
        }
    }

    /// 滑鼠在牠搆得到的地方：在地面（或牠站的視窗頂）附近、不在頭頂老高的地方，水平距離在 `max_dx` 以內。
    fn cursor_reachable(&self, (cx, cy): (f32, f32), env: &Env, max_dx: f32) -> bool {
        let h = env.pet_height;
        let (lo, hi) = walk_bounds(env);
        cy <= self.y + h * 0.5
            && cy >= self.y - h * CHASE_MAX_ABOVE_HEIGHTS
            && (cx - self.x).abs() <= max_dx
            && cx >= lo - h
            && cx <= hi + h
            && self.block_at(cx, self.y, env).is_none()
    }

    fn finish_after(&mut self, t: f32, secs: f32, now: f64) {
        if t >= secs {
            self.set_idle(now);
        }
    }

    fn should_sleep(&self, env: &Env) -> bool {
        env.idle_input_secs >= env.sleep_after_secs || self.focus_sleepy(env)
    }

    /// 專注到後段，該睡著了（剛被點醒的那一陣子除外）。
    fn focus_sleepy(&self, env: &Env) -> bool {
        env.focus_progress.is_some_and(|p| p >= FOCUS_ASLEEP_FROM)
            && self.last_now >= self.focus_awake_until
    }

    /// 站在地上或視窗頂端；腳下的東西不見了（走出視窗邊緣、視窗被移走、工作列收起）就掉下去。
    fn stand(&mut self, env: &Env, now: f64) {
        self.px_per_dip_hint = env.px_per_dip;
        // 站著的視窗被拖動：跟著視窗一起移動（上下左右都跟）。
        if let Some((window, last_left)) = self.riding
            && let Some(left) = env
                .platforms
                .iter()
                .find(|p| p.window == window)
                .map(|p| p.window_left)
        {
            let dx = left - last_left;
            let x = (self.x + dx).clamp(env.min_x, env.max_x);
            if let Some(p) = env
                .platforms
                .iter()
                .find(|p| p.window == window && x >= p.left && x <= p.right)
            {
                if (dx.abs() + (p.y - self.y).abs()) > RIDE_NOTICE_PX
                    && now - self.last_ride_notice >= RIDE_NOTICE_EVERY_SECS
                {
                    self.last_ride_notice = now;
                    self.happen(Happening::Riding);
                }
                self.x = x;
                self.y = p.y;
                self.riding = Some((window, left));
                return;
            }
        }
        self.x = self.x.clamp(env.min_x, env.max_x);
        if let Some(p) = env.platforms.iter().find(|p| {
            (p.y - self.y).abs() <= PLATFORM_SNAP_PX && self.x >= p.left && self.x <= p.right
        }) {
            self.y = p.y;
            self.riding = Some((p.window, p.window_left));
        } else if let Some(y) = self.small_gap_y(self.x, self.y, env) {
            // 跨過兩個視窗中間的細縫：照樣站著（`riding` 留著前一個，走到下一個上面時換掉）。
            self.y = y;
        } else if self.y < env.ground_y - 0.5 {
            self.riding = None;
            self.set_mode(Mode::Fall { vx: 0.0, vy: 0.0 }, now);
        } else {
            self.riding = None;
            self.y = env.ground_y;
        }
    }

    fn pick_next_activity(&mut self, now: f64, env: &Env) {
        let drowsy = env.focus_progress.is_some_and(|p| p >= FOCUS_DROWSY_FROM);
        let sleepy_mul = if drowsy { FOCUS_DROWSY_MUL } else { 1.0 };
        let doze = if drowsy || env.idle_input_secs >= DOZE_AFTER_IDLE_SECS {
            NEXT_DOZE * sleepy_mul
        } else {
            0.0
        };
        let walk = match env.activity {
            _ if env.held => 0.0,
            Activity::Lively => NEXT_WALK * 1.5,
            Activity::Normal => NEXT_WALK,
            Activity::Calm => 0.0,
        };
        self.activity = env.activity;
        let sit = if env.activity == Activity::Calm {
            NEXT_SIT * SIT_CALM_MUL
        } else {
            NEXT_SIT
        };
        let moving = env.activity != Activity::Calm && !env.held;
        let spin = NEXT_SPIN;
        let roll = if moving { NEXT_ROLL } else { 0.0 };
        let dance = if env.music { NEXT_DANCE } else { 0.0 };
        let choices = [
            walk,
            NEXT_HOP,
            NEXT_LOOK,
            NEXT_STRETCH,
            doze,
            NEXT_YAWN * sleepy_mul,
            sit,
            spin,
            roll,
            dance,
            NEXT_IDLE,
        ];
        let total: f32 = choices.iter().sum();
        let mut pick = self.rand01() * total;
        let mut index = choices.len() - 1;
        for (i, w) in choices.iter().enumerate() {
            if pick < *w {
                index = i;
                break;
            }
            pick -= w;
        }
        match index {
            0 => {
                let dir = self.pick_dir(0.0, env);
                let until = now + self.rand_range(WALK_SECS) as f64;
                let run_chance = if env.activity == Activity::Lively {
                    RUN_CHANCE_LIVELY
                } else {
                    RUN_CHANCE
                };
                let speed_mul = if self.rand01() < run_chance {
                    RUN_SPEED_MUL
                } else {
                    self.rand_range(WALK_SPEED_MUL)
                };
                self.set_mode(
                    Mode::Walk {
                        dir,
                        until,
                        speed_mul,
                    },
                    now,
                );
            }
            1 => {
                if self.rand01() < NOTE_ON_HOP_CHANCE {
                    self.emote(Emote::Note);
                }
                self.set_mode(Mode::Hop, now);
            }
            2 => {
                if self.rand01() < QUESTION_ON_LOOK_CHANCE {
                    self.emote(Emote::Question);
                }
                self.look_origin_left = self.facing_left;
                self.set_mode(Mode::Look, now);
            }
            3 => self.set_mode(Mode::Stretch, now),
            4 => self.set_mode(Mode::Doze, now),
            5 => self.set_mode(Mode::Yawn, now),
            6 => {
                let until = now + self.rand_range(SIT_SECS) as f64;
                self.set_mode(Mode::Sit { until }, now);
            }
            7 => self.set_mode(Mode::Spin, now),
            8 => {
                let dir = self.pick_dir(ROLL_DIST_HEIGHTS * env.pet_height, env);
                self.set_mode(Mode::Roll { dir }, now);
            }
            9 => {
                let until = now + self.rand_range(DANCE_SECS) as f64;
                self.set_mode(Mode::Dance { until }, now);
            }
            _ => self.set_idle(now),
        }
    }

    fn set_idle(&mut self, now: f64) {
        if self.script {
            self.set_mode(Mode::Script(Act::Await), now);
            return;
        }
        let range = match self.activity {
            Activity::Lively => IDLE_SECS_LIVELY,
            Activity::Normal => IDLE_SECS,
            Activity::Calm => IDLE_SECS_CALM,
        };
        let until = now + self.rand_range(range) as f64;
        self.set_mode(Mode::Idle { until }, now);
    }

    fn set_mode(&mut self, mode: Mode, now: f64) {
        self.mode = mode;
        self.mode_start = now;
    }

    fn rand01(&mut self) -> f32 {
        // xorshift64：只拿來挑動作與時間，不需要密碼學等級。
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        (self.rng >> 40) as f32 / (1u64 << 24) as f32
    }

    fn rand_range(&mut self, (lo, hi): (f32, f32)) -> f32 {
        lo + (hi - lo) * self.rand01()
    }
}

/// 慢進慢出（smoothstep）。
fn ease_in_out(p: f32) -> f32 {
    let p = p.clamp(0.0, 1.0);
    p * p * (3.0 - 2.0 * p)
}

/// 彈出來：衝過頭一點再回到 1（easeOutBack）。
fn ease_out_back(p: f32) -> f32 {
    const OVERSHOOT: f32 = 1.70158;
    let q = p.clamp(0.0, 1.0) - 1.0;
    1.0 + (OVERSHOOT + 1.0) * q * q * q + OVERSHOOT * q * q
}

/// 走路的速度倍率：起步後 `WALK_EASE_SECS` 內加速到全速、停步前同樣時間內減速（smoothstep）。
fn walk_ease(elapsed: f32, remaining: f32) -> f32 {
    let smooth = |x: f32| {
        let x = x.clamp(0.0, 1.0);
        x * x * (3.0 - 2.0 * x)
    };
    (smooth(elapsed / WALK_EASE_SECS) * smooth(remaining / WALK_EASE_SECS)).max(0.05)
}

/// 呼吸：身體慢慢長高、縮回來，寬度反向變化。
fn breathe(pose: &mut Pose, t: f32, breath: &Breath) {
    let b = (std::f32::consts::TAU * t / breath.secs).sin();
    pose.scale_y = breath.rest + breath.height * b;
    pose.scale_x = 1.0 - breath.width * b;
}

/// 一次跳躍（`p` 0～1）：先蹲（預備動作）→ 起跳時拉長、到最高點恢復 → 落地壓扁。
/// 寬度跟著高度反向變化，體積看起來不變（壓縮與伸展）。
fn jump_pose(pose: &mut Pose, p: f32, jump: &Jump) {
    use std::f32::consts::PI;
    let p = p.clamp(0.0, 1.0);
    let squash = jump.squash;
    let air_end = 1.0 - JUMP_LAND;
    let scale_y = if p < JUMP_CROUCH {
        1.0 - squash * (PI / 2.0 * p / JUMP_CROUCH).sin()
    } else if p < air_end {
        let q = (p - JUMP_CROUCH) / (air_end - JUMP_CROUCH);
        pose.lift = -jump.height * (PI * q).sin();
        1.0 + squash * JUMP_STRETCH * (PI * q).cos().abs()
    } else {
        1.0 - squash * (PI * (p - air_end) / JUMP_LAND).sin()
    };
    pose.scale_y = scale_y;
    pose.scale_x = 1.0 + (1.0 - scale_y) * WIDTH_PER_SQUASH;
}

/// 散步能走的左右範圍（腳底中心點）。
/// 沿著螢幕邊滑下來停在哪個高度（從這裡蹬牆跳下來）。
fn slide_stop(env: &Env) -> f32 {
    env.ground_y - env.pet_height * SLIDE_STOP_HEIGHTS
}

fn walk_bounds(env: &Env) -> (f32, f32) {
    (env.min_x, env.max_x)
}

/// 測試用：地面在 y = 1000、身高 128 的一般環境（`petcore` 的測試也用，所以不能只在這裡的測試裡有）。
#[doc(hidden)]
pub fn test_env() -> Env {
    Env {
        ground_y: 1000.0,
        min_x: 100.0,
        max_x: 1800.0,
        px_per_dip: 1.0,
        idle_input_secs: 0.0,
        sleep_after_secs: 300.0,
        walk_speed_dip: None,
        cursor: None,
        held: false,
        pet_height: 128.0,
        pet_half_width: 50.0,
        platforms: Vec::new(),
        activity: Activity::Normal,
        blocks: Vec::new(),
        invisible_floor: false,
        invisible_walls: (false, false),
        invisible_ceiling: false,
        wall_left: 36.0,
        wall_right: 1864.0,
        ceiling: 0.0,
        item: None,
        critter: None,
        focus_progress: None,
        music: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = 1.0 / 60.0;

    use super::test_env as env;

    #[test]
    fn hops_into_the_box_peeks_and_hops_out() {
        let env = env();
        let mut now = 0.0;
        let mut pet = Pet::new(500.0, 1000.0, now, 3);
        assert!(pet.enter_box(6.0, now));
        run(&mut pet, &mut now, 2.0, &env);
        let inside = pet.pose(now);
        assert!(
            inside.box_alpha > 0.0 && inside.lift > 0.0,
            "sunk into the box"
        );
        let facing = pet.facing_left;
        run(&mut pet, &mut now, BOX_PEEK_SECS, &env);
        assert_ne!(pet.facing_left, facing, "peeks the other way");
        run(&mut pet, &mut now, 4.5, &env);
        assert_eq!(pet.pose(now).box_alpha, 0.0, "hopped out, box gone");
        assert_eq!(pet.state(), states::IDLE);
        // 正在走路就不鑽。
        let mut walker = Pet::new(500.0, 1000.0, now, 3);
        walker.set_mode(
            Mode::Walk {
                dir: 1.0,
                until: now + 5.0,
                speed_mul: 1.0,
            },
            now,
        );
        assert!(!walker.enter_box(6.0, now));
    }

    #[test]
    fn clones_pop_out_bounce_and_merge_back_with_a_sparkle() {
        let env = env();
        let mut now = 0.0;
        let mut pet = Pet::new(500.0, 1000.0, now, 5);
        assert!(pet.split(now));
        pet.drain_emotes();
        run(&mut pet, &mut now, 1.0, &env);
        let c = pet.pose(now).clones.expect("clones are out");
        assert!(c.offset > 0.5 && c.alpha > 0.0);
        let mut sparkled = false;
        for _ in 0..(CLONE_SECS / DT) as usize {
            now += DT as f64;
            pet.update(now, DT, &env);
            sparkled |= pet.drain_emotes().contains(&Emote::Star);
        }
        assert!(sparkled, "merging back sparkles");
        assert_eq!(pet.pose(now).clones, None);
        assert_eq!(pet.state(), states::IDLE);
    }

    #[test]
    fn dances_while_music_plays_and_stops_with_it() {
        let mut env = env();
        env.music = true;
        let mut now = 0.0;
        let mut pet = Pet::new(500.0, 1000.0, now, 7);
        let mut danced = 0.0;
        let mut notes = 0;
        for _ in 0..(120.0 / DT) as usize {
            now += DT as f64;
            pet.update(now, DT, &env);
            if matches!(pet.mode, Mode::Dance { .. }) {
                danced += DT;
            }
            notes += pet
                .drain_emotes()
                .iter()
                .filter(|e| **e == Emote::Note)
                .count();
        }
        assert!(danced > 30.0, "dances a good part of the time: {danced}s");
        assert!(notes > 5, "notes pop up while dancing: {notes}");
        pet.dance(now);
        env.music = false;
        run(&mut pet, &mut now, 0.1, &env);
        assert!(!matches!(pet.mode, Mode::Dance { .. }));
        // 沒在放音樂就不會自己挑到。
        for _ in 0..(120.0 / DT) as usize {
            now += DT as f64;
            pet.update(now, DT, &env);
            assert!(!matches!(pet.mode, Mode::Dance { .. }));
        }
    }

    fn run(pet: &mut Pet, now: &mut f64, secs: f32, env: &Env) -> bool {
        let mut landed = false;
        for _ in 0..(secs / DT) as usize {
            *now += DT as f64;
            landed |= pet.update(*now, DT, env);
        }
        landed
    }

    #[test]
    fn dropped_pet_falls_to_ground_and_settles() {
        let env = env();
        let mut now = 0.0;
        let mut pet = Pet::new(500.0, 1000.0, now, 42);
        pet.input(Input::PointerDown { x: 500.0, y: 950.0 }, now, &env);
        pet.input(Input::PointerMove { x: 600.0, y: 400.0 }, now, &env);
        assert_eq!(pet.state(), states::DRAG);
        assert_eq!((pet.x, pet.y), (600.0, 450.0));
        pet.input(Input::PointerUp, now, &env);
        assert_eq!(pet.state(), states::FALL);
        assert!(run(&mut pet, &mut now, 2.0, &env), "should land within 2s");
        assert_eq!(pet.y, env.ground_y);
        assert_ne!(pet.state(), states::FALL);
        assert!(
            pet.drain_emotes()
                .iter()
                .any(|e| matches!(e, Emote::Dust { .. })),
            "landing kicks up dust"
        );
    }

    #[test]
    fn small_press_is_a_click_that_looks_up_without_hearts() {
        let env = env();
        let mut pet = Pet::new(500.0, 1000.0, 0.0, 1);
        pet.input(Input::PointerDown { x: 500.0, y: 950.0 }, 0.0, &env);
        pet.input(Input::PointerMove { x: 502.0, y: 951.0 }, 0.0, &env);
        pet.input(Input::PointerUp, 0.0, &env);
        assert!(
            [states::LOOK, states::SPIN].contains(&pet.state()),
            "a click looks around or spins, got {}",
            pet.state()
        );
        assert_eq!((pet.x, pet.y), (500.0, 1000.0));
        assert!(
            pet.drain_emotes().is_empty(),
            "hearts are for petting, not for a click"
        );
    }

    #[test]
    fn never_leaves_the_screen() {
        let env = env();
        let mut now = 0.0;
        let mut pet = Pet::new(500.0, 1000.0, now, 7);
        for _ in 0..20_000 {
            now += DT as f64;
            pet.update(now, DT, &env);
            // 爬牆時腳貼著螢幕邊、跳下來時在空中；其餘時間都站在地上、身體在螢幕裡。
            assert!((env.wall_left..=env.wall_right).contains(&pet.x));
            assert!(pet.y <= env.ground_y);
            if !matches!(pet.state(), states::CLIMB | states::FALL | states::LAND) {
                assert!(
                    (env.min_x..=env.max_x).contains(&pet.x),
                    "x = {} in {}",
                    pet.x,
                    pet.state()
                );
                assert_eq!(pet.y, env.ground_y);
            }
        }
    }

    #[test]
    fn idle_life_has_variety() {
        let mut env = env();
        env.idle_input_secs = DOZE_AFTER_IDLE_SECS + 1.0;
        let mut now = 0.0;
        let mut pet = Pet::new(500.0, 1000.0, now, 11);
        let mut seen = std::collections::BTreeSet::new();
        for _ in 0..(600.0 / DT) as usize {
            now += DT as f64;
            pet.update(now, DT, &env);
            seen.insert(pet.state());
            // 眨眼只是待機中閃一下的畫面，看 pose 才看得到。
            seen.insert(pet.pose(now).state);
        }
        for s in [
            states::IDLE,
            states::WALK,
            states::HOP,
            states::LOOK,
            states::WAKE,
            states::DOZE,
            states::YAWN,
            states::SIT,
            states::BLINK,
        ] {
            assert!(seen.contains(s), "never saw {s} in 10 minutes: {seen:?}");
        }
    }

    #[test]
    fn rubbing_the_pet_makes_it_happy() {
        let env = env();
        let mut pet = Pet::new(500.0, 1000.0, 0.0, 5);
        let mut now = 0.0;
        for i in 0..8 {
            now += 0.1;
            let x = if i % 2 == 0 { 480.0 } else { 520.0 };
            pet.input(Input::Hover { x }, now, &env);
        }
        assert_eq!(pet.state(), states::HAPPY);
        assert!(pet.drain_emotes().contains(&Emote::Hearts));
    }

    #[test]
    fn slow_hover_is_not_petting() {
        let env = env();
        let mut pet = Pet::new(500.0, 1000.0, 0.0, 5);
        for i in 0..8 {
            let x = if i % 2 == 0 { 480.0 } else { 520.0 };
            pet.input(Input::Hover { x }, i as f64 * 1.0, &env);
        }
        assert_ne!(pet.state(), states::HAPPY);
    }

    #[test]
    fn fast_drag_sweats() {
        let env = env();
        let mut now = 0.0;
        let mut pet = Pet::new(500.0, 1000.0, now, 3);
        pet.input(Input::PointerDown { x: 500.0, y: 950.0 }, now, &env);
        for i in 0..30 {
            now += DT as f64;
            pet.input(
                Input::PointerMove {
                    x: 500.0 + i as f32 * 60.0,
                    y: 700.0,
                },
                now,
                &env,
            );
            pet.update(now, DT, &env);
        }
        assert!(pet.drain_emotes().contains(&Emote::Sweat));
    }

    #[test]
    fn looks_toward_a_nearby_cursor() {
        let mut env = env();
        let mut now = 0.0;
        let mut pet = Pet::new(500.0, 1000.0, now, 9);
        env.cursor = Some((300.0, 950.0));
        pet.update(now, DT, &env);
        now += DT as f64;
        pet.update(now, DT, &env);
        // 轉身是一個動作：剛開始還面向原本那邊、身體壓窄，轉完才面向滑鼠。
        let mid = pet.pose(now);
        assert!(mid.scale_x < 1.0, "turning squeezes the body");
        run(&mut pet, &mut now, TURN_SECS + 0.05, &env);
        assert!(pet.pose(now).flip, "faces left toward the cursor");
    }

    #[test]
    fn sleeps_when_idle_and_wakes_on_input() {
        let mut env = env();
        let mut now = 0.0;
        let mut pet = Pet::new(500.0, 1000.0, now, 3);
        env.idle_input_secs = 301.0;
        run(&mut pet, &mut now, 0.1, &env);
        assert_eq!(pet.state(), states::SLEEP);
        assert!(pet.pose(now).zzz.is_some());
        env.idle_input_secs = 0.2;
        run(&mut pet, &mut now, 0.1, &env);
        assert_eq!(pet.state(), states::IDLE);
    }

    #[test]
    fn dozes_off_late_in_focus_and_stretches_awake_for_the_break() {
        let mut env = env();
        let mut now = 0.0;
        let mut pet = Pet::new(500.0, 1000.0, now, 3);
        // 使用者一直在打字。
        env.idle_input_secs = 0.0;
        env.focus_progress = Some(FOCUS_ASLEEP_FROM - 0.05);
        run(&mut pet, &mut now, 0.1, &env);
        assert_ne!(pet.state(), states::SLEEP);
        env.focus_progress = Some(FOCUS_ASLEEP_FROM);
        run(&mut pet, &mut now, 0.1, &env);
        assert_eq!(pet.state(), states::SLEEP);
        // 換休息：伸懶腰醒來，不是「你回來啦」。
        env.focus_progress = None;
        pet.drain_happenings();
        run(&mut pet, &mut now, 0.1, &env);
        assert_eq!(pet.state(), states::WAKE);
        assert!(pet.drain_happenings().is_empty());
    }

    #[test]
    fn a_click_wakes_it_during_focus_for_a_while() {
        let mut env = env();
        let mut now = 0.0;
        let mut pet = Pet::new(500.0, 1000.0, now, 3);
        env.idle_input_secs = 0.0;
        env.focus_progress = Some(0.9);
        run(&mut pet, &mut now, 0.1, &env);
        assert_eq!(pet.state(), states::SLEEP);
        pet.drain_happenings();
        pet.input(Input::PointerDown { x: 500.0, y: 950.0 }, now, &env);
        pet.input(Input::PointerUp, now, &env);
        assert!(
            pet.drain_happenings().contains(&Happening::Clicked {
                during: ClickedDuring::Drowsy
            }),
            "woken by the click: it gets the sleepy lines"
        );
        run(&mut pet, &mut now, FOCUS_REWAKE_SECS as f32 - 1.0, &env);
        assert_ne!(pet.state(), states::SLEEP);
        run(&mut pet, &mut now, 10.0, &env);
        assert_eq!(pet.state(), states::SLEEP);
    }

    #[test]
    fn attention_pops_an_alert_once() {
        let env = env();
        let mut pet = Pet::new(500.0, 1000.0, 0.0, 4);
        pet.set_attention(true, 0.0);
        pet.set_attention(true, 0.1);
        assert_eq!(pet.state(), states::NOTIFY);
        assert_eq!(pet.drain_emotes(), vec![Emote::Alert]);
        pet.set_attention(false, 0.2);
        let _ = env;
        assert_eq!(pet.state(), states::IDLE);
    }

    #[test]
    fn falls_when_ground_drops_away() {
        let mut env = env();
        let mut now = 0.0;
        let mut pet = Pet::new(500.0, 1000.0, now, 9);
        env.ground_y = 1040.0; // 工作列收起來了
        run(&mut pet, &mut now, 0.05, &env);
        assert_eq!(pet.state(), states::FALL);
        run(&mut pet, &mut now, 1.0, &env);
        assert_eq!(pet.y, 1040.0);
    }

    /// 拖著往右甩、放手：會往右飛一段，撞到右邊反彈，最後落地。
    fn throw_right(pet: &mut Pet, now: &mut f64, env: &Env) {
        pet.input(
            Input::PointerDown {
                x: pet.x,
                y: pet.y - 50.0,
            },
            *now,
            env,
        );
        for _ in 0..10 {
            *now += DT as f64;
            let (x, y) = (pet.x + 30.0, pet.y - 50.0 - 10.0);
            pet.input(Input::PointerMove { x, y }, *now, env);
            pet.update(*now, DT, env);
        }
        pet.input(Input::PointerUp, *now, env);
    }

    #[test]
    fn thrown_pet_flies_with_momentum_and_bounces_off_walls() {
        let env = env();
        let mut now = 0.0;
        let mut pet = Pet::new(1500.0, 1000.0, now, 2);
        throw_right(&mut pet, &mut now, &env);
        let released_at = pet.x;
        let mut hit_wall = false;
        for _ in 0..(3.0 / DT) as usize {
            now += DT as f64;
            pet.update(now, DT, &env);
            hit_wall |= pet.x >= env.max_x;
        }
        assert!(hit_wall, "flew right into the wall");
        assert!(
            pet.x < env.max_x && pet.x > released_at - 400.0,
            "bounced back a little"
        );
        assert_eq!(pet.y, env.ground_y);
    }

    #[test]
    fn lands_on_a_window_top_and_walks_off_its_edge() {
        let mut env = env();
        env.platforms = vec![Platform {
            left: 400.0,
            right: 600.0,
            y: 700.0,
            window: 1,
            window_left: 400.0,
            sides: (None, None),
            bottom: 1000.0,
        }];
        let mut now = 0.0;
        let mut pet = Pet::new(500.0, 1000.0, now, 6);
        pet.input(Input::PointerDown { x: 500.0, y: 950.0 }, now, &env);
        pet.input(Input::PointerMove { x: 500.0, y: 450.0 }, now, &env);
        pet.input(Input::PointerUp, now, &env);
        run(&mut pet, &mut now, 1.0, &env);
        assert_eq!(pet.y, 700.0, "landed on the window top, not the floor");
        // 一直待在上面散步，遲早會走出邊緣掉到地上。
        let mut fell = false;
        for _ in 0..(120.0 / DT) as usize {
            now += DT as f64;
            pet.update(now, DT, &env);
            if pet.y == env.ground_y {
                fell = true;
                break;
            }
        }
        assert!(fell, "walked off the edge and fell to the floor");
    }

    /// 站在左邊視窗（200～800、頂端 700）邊緣附近往右走 6 秒；右邊放 `right` 這個視窗。走到閒下來為止。
    /// 回傳：牠最後站在哪個視窗（`None` = 地上）、途中有沒有抓著側邊爬、有沒有停下來探頭。
    fn walk_to_right_edge(right: Platform, seed: u64) -> (Option<isize>, bool, bool) {
        let mut env = env();
        env.platforms = vec![
            Platform {
                left: 200.0,
                right: 800.0,
                y: 700.0,
                window: 1,
                window_left: 200.0,
                sides: (Some(1000.0), Some(1000.0)),
                bottom: 1000.0,
            },
            right,
        ];
        let mut now = 0.0;
        let mut pet = Pet::new(700.0, 700.0, now, seed);
        pet.stand(&env, now);
        pet.set_mode(
            Mode::Walk {
                dir: 1.0,
                until: now + 6.0,
                speed_mul: 1.0,
            },
            now,
        );
        let (mut climbed, mut looked) = (false, false);
        for _ in 0..(30.0 / DT) as usize {
            now += DT as f64;
            pet.update(now, DT, &env);
            climbed |= matches!(pet.mode, Mode::ClimbOver { .. });
            looked |= matches!(pet.mode, Mode::Look);
            if matches!(pet.mode, Mode::Idle { .. }) {
                break;
            }
        }
        let on = (pet.y < env.ground_y)
            .then(|| {
                env.platforms
                    .iter()
                    .find(|p| (p.y - pet.y).abs() < 1.0 && pet.x >= p.left && pet.x <= p.right)
                    .map(|p| p.window)
            })
            .flatten();
        (on, climbed, looked)
    }

    /// 右邊的視窗：左邊緣在 `left`、頂端在 `y`。
    fn right_window(left: f32, y: f32) -> Platform {
        Platform {
            left,
            right: left + 600.0,
            y,
            window: 2,
            window_left: left,
            sides: (Some(1000.0), Some(1000.0)),
            bottom: 1000.0,
        }
    }

    #[test]
    fn steps_over_a_hairline_gap_between_windows() {
        // 身寬 100：縫 3 像素直接走過去，不跳也不掉。
        let (on, ..) = walk_to_right_edge(right_window(803.0, 700.0), 6);
        assert_eq!(on, Some(2));
    }

    #[test]
    fn leaps_across_a_gap_onto_the_next_window() {
        // 同高、縫 120；對面稍高 40、縫 60；對面低 200、縫 100：都跳得過去。
        for (left, y) in [(920.0, 700.0), (860.0, 660.0), (900.0, 900.0)] {
            let (on, climbed, _) = walk_to_right_edge(right_window(left, y), 6);
            assert_eq!((on, climbed), (Some(2), false), "window at {left}, top {y}");
        }
    }

    #[test]
    fn leaps_to_the_side_of_a_much_taller_window_and_climbs_up() {
        // 對面高出 300（超過半個身高）、縫 80：跳過去抓住側邊往上爬，最後站在它頂上。
        let (on, climbed, _) = walk_to_right_edge(right_window(880.0, 400.0), 6);
        assert_eq!((on, climbed), (Some(2), true));
    }

    #[test]
    fn just_out_of_reach_sometimes_tries_and_falls_short_farther_only_looks() {
        // 身寬 100，跳得到 150。縫 180（只差一點）：多半停下來看，偶爾硬跳、掉到地上；縫 250：只看不跳。從來不會到對面。
        for (left, may_try) in [(980.0, true), (1050.0, false)] {
            let (mut looked, mut fell) = (0, 0);
            for seed in 1..=40 {
                match walk_to_right_edge(right_window(left, 700.0), seed) {
                    (Some(1), _, true) => looked += 1,
                    (None, ..) => fell += 1,
                    other => panic!("gap at {left}, seed {seed}: {other:?}"),
                }
            }
            assert!(
                if may_try {
                    looked > fell && fell > 0
                } else {
                    fell == 0
                },
                "gap at {left}: looked {looked}, fell {fell}"
            );
        }
    }

    #[test]
    fn thrown_from_one_window_onto_another_stays_there() {
        let mut env = env();
        env.platforms = vec![
            Platform {
                left: 400.0,
                right: 900.0,
                y: 700.0,
                window: 1,
                window_left: 400.0,
                sides: (None, None),
                bottom: 1000.0,
            },
            Platform {
                left: 400.0,
                right: 900.0,
                y: 400.0,
                window: 2,
                window_left: 400.0,
                sides: (None, None),
                bottom: 1000.0,
            },
        ];
        let mut now = 0.0;
        let mut pet = Pet::new(500.0, 700.0, now, 6);
        run(&mut pet, &mut now, 0.1, &env);
        assert_eq!(pet.attached_window(), Some(1));
        pet.input(Input::PointerDown { x: 500.0, y: 650.0 }, now, &env);
        pet.input(Input::PointerMove { x: 500.0, y: 300.0 }, now, &env);
        pet.input(Input::PointerUp, now, &env);
        run(&mut pet, &mut now, 2.0, &env);
        assert_eq!(
            pet.y, 400.0,
            "stays on the upper window instead of snapping back to the one it was picked from"
        );
        assert_eq!(pet.attached_window(), Some(2));
    }

    #[test]
    fn window_moving_away_drops_the_pet() {
        let mut env = env();
        env.platforms = vec![Platform {
            left: 400.0,
            right: 600.0,
            y: 700.0,
            window: 1,
            window_left: 400.0,
            sides: (None, None),
            bottom: 1000.0,
        }];
        let mut now = 0.0;
        let mut pet = Pet::new(500.0, 700.0, now, 6);
        run(&mut pet, &mut now, 0.1, &env);
        assert_eq!(pet.y, 700.0);
        env.platforms.clear();
        run(&mut pet, &mut now, 1.0, &env);
        assert_eq!(pet.y, env.ground_y);
    }

    #[test]
    fn calm_pet_stays_put() {
        let mut env = env();
        env.activity = Activity::Calm;
        let mut now = 0.0;
        let mut pet = Pet::new(500.0, 1000.0, now, 13);
        for _ in 0..(300.0 / DT) as usize {
            now += DT as f64;
            pet.update(now, DT, &env);
            assert_ne!(pet.state(), states::WALK);
        }
        assert_eq!(pet.x, 500.0);
    }

    #[test]
    fn holds_still_while_the_cursor_rests_on_it_or_its_cards() {
        let mut env = env();
        env.activity = Activity::Lively;
        let mut now = 0.0;
        let mut pet = Pet::new(900.0, 1000.0, now, 13);
        while pet.state() != states::WALK {
            run(&mut pet, &mut now, 1.0, &env);
            assert!(now < 600.0, "never went for a walk");
        }
        env.held = true;
        run(&mut pet, &mut now, DT, &env);
        let x = pet.x;
        for _ in 0..(300.0 / DT) as usize {
            now += DT as f64;
            pet.update(now, DT, &env);
            assert_eq!(pet.x, x, "moved while held at {now:.1}s ({})", pet.state());
        }
        env.held = false;
        run(&mut pet, &mut now, 120.0, &env);
        assert_ne!(pet.x, x, "walks again once the cursor leaves");
    }

    /// 滑鼠停在地上：散步、翻滾、追小蟲都不會走到它底下（走到就被當成要點牠，再也不動）。
    #[test]
    fn never_wanders_onto_a_resting_cursor() {
        let mut env = env();
        env.activity = Activity::Lively;
        let cursor_x = 1000.0;
        env.cursor = Some((cursor_x, 960.0));
        for critter in [None, Some((1100.0, 900.0))] {
            env.critter = critter;
            for start in [600.0, 1400.0] {
                let (mut now, mut pet) = (0.0, Pet::new(start, 1000.0, 0.0, 13));
                let (mut low, mut high) = (start, start);
                for _ in 0..(600.0 / DT) as usize {
                    now += DT as f64;
                    pet.update(now, DT, &env);
                    if [states::WALK, states::ROLL].contains(&pet.state()) && pet.y == env.ground_y
                    {
                        assert!(
                            (pet.x - cursor_x).abs() > env.pet_half_width,
                            "{} onto the cursor at {now:.1}s (x {}, critter {critter:?})",
                            pet.state(),
                            pet.x
                        );
                    }
                    (low, high) = (low.min(pet.x), high.max(pet.x));
                }
                // 小蟲在測試裡不會飛走，牠會一直回去追。
                assert!(
                    critter.is_some() || high - low > 300.0,
                    "stopped wandering ({low} to {high})"
                );
            }
        }
    }

    #[test]
    fn climbs_up_the_side_of_a_window_and_stands_on_top() {
        let mut env = env();
        env.activity = Activity::Lively;
        env.platforms = vec![Platform {
            left: 700.0,
            right: 1100.0,
            y: 600.0,
            window: 1,
            window_left: 700.0,
            sides: (Some(950.0), Some(950.0)),
            bottom: 950.0,
        }];
        let mut now = 0.0;
        let mut pet = Pet::new(300.0, 1000.0, now, 17);
        let (mut climbed, mut on_top) = (false, false);
        for _ in 0..(900.0 / DT) as usize {
            now += DT as f64;
            pet.update(now, DT, &env);
            if pet.state() == states::CLIMB && (pet.x == 700.0 || pet.x == 1100.0) {
                climbed = true;
                assert!(
                    pet.glows(&env, now).is_empty(),
                    "a window is visible: no red glow"
                );
            } else if climbed && pet.y == 600.0 && pet.state() != states::CLIMB {
                on_top = true;
                break;
            }
        }
        assert!(
            climbed && on_top,
            "climbed the window's side {climbed}, stood on its top {on_top}"
        );
    }

    /// 從地上貼著 `climbed_window` 的左緣，已經往上爬了兩秒。
    fn climbing_a_window(env: &mut Env) -> (Pet, f64) {
        env.platforms = vec![climbed_window(0.0, 0.0)];
        let mut now = 0.0;
        let mut pet = Pet::new(700.0, env.ground_y, now, 17);
        let edge = env.window_side(1, 1.0).unwrap();
        pet.climb_window(edge, 1.0, 100.0, now);
        run(&mut pet, &mut now, 2.0, env);
        assert_eq!(pet.state(), states::CLIMB);
        assert!(pet.y < env.ground_y - env.pet_height * 0.5, "y {}", pet.y);
        (pet, now)
    }

    fn climbed_window(dx: f32, dy: f32) -> Platform {
        Platform {
            left: 700.0 + dx,
            right: 1100.0 + dx,
            y: 400.0 + dy,
            window: 1,
            window_left: 700.0 + dx,
            sides: (Some(1000.0 + dy), Some(1000.0 + dy)),
            bottom: 1000.0 + dy,
        }
    }

    #[test]
    fn keeps_climbing_along_when_the_window_is_dragged() {
        let mut env = env();
        let (mut pet, mut now) = climbing_a_window(&mut env);
        let mut before = pet.y;
        for i in 1..=10 {
            let i = i as f32;
            env.platforms = vec![climbed_window(20.0 * i, -10.0 * i)];
            run(&mut pet, &mut now, DT, &env);
            assert_eq!(pet.x, 700.0 + 20.0 * i, "stays on the window's edge");
            assert!(pet.y < before - 10.0, "rises with the window and climbs");
            before = pet.y;
        }
        run(&mut pet, &mut now, 12.0, &env);
        assert_eq!(pet.y, 300.0, "on top of the window where it is now");
    }

    #[test]
    fn climbs_to_the_new_top_when_the_window_is_resized() {
        let mut env = env();
        let (mut pet, mut now) = climbing_a_window(&mut env);
        let before = pet.y;
        env.platforms[0].y = 250.0;
        run(&mut pet, &mut now, DT, &env);
        assert!((pet.y - before).abs() < 10.0, "stays where it was");
        run(&mut pet, &mut now, 12.0, &env);
        assert_eq!(pet.y, 250.0);
    }

    #[test]
    fn lets_go_when_the_window_it_climbs_is_gone_or_covered() {
        // 關掉（縮到最小、放到最大也是不在清單裡）；頂端靠這邊的角被蓋住；牠旁邊這截被蓋住。
        let gone: Vec<Platform> = Vec::new();
        let corner_covered = Platform {
            left: 900.0,
            sides: (None, Some(1000.0)),
            ..climbed_window(0.0, 0.0)
        };
        let side_covered = Platform {
            sides: (Some(420.0), Some(1000.0)),
            ..climbed_window(0.0, 0.0)
        };
        for platforms in [gone, vec![corner_covered], vec![side_covered]] {
            let mut env = env();
            let (mut pet, mut now) = climbing_a_window(&mut env);
            env.platforms = platforms;
            run(&mut pet, &mut now, DT, &env);
            assert_eq!(pet.state(), states::FALL, "{:?}", env.platforms);
            run(&mut pet, &mut now, 1.0, &env);
            assert_eq!(pet.y, env.ground_y, "{:?}", env.platforms);
        }
    }

    /// 把 `climbed_window` 左右甩 `secs` 秒（一秒來回 `per_sec` 趟、左右各 `reach` 像素）；回傳途中有沒有頭暈。
    fn shake_window(
        pet: &mut Pet,
        now: &mut f64,
        env: &mut Env,
        (secs, per_sec, reach): (f32, f32, f32),
    ) -> bool {
        let mut dizzy = false;
        for i in 0..(secs / DT) as usize {
            let phase = std::f32::consts::TAU * per_sec * i as f32 * DT;
            env.platforms = vec![climbed_window((reach * phase.sin()).round(), 0.0)];
            *now += DT as f64;
            pet.update(*now, DT, env);
            dizzy |= matches!(pet.mode, Mode::Dizzy { .. });
        }
        dizzy
    }

    #[test]
    fn a_wildly_shaken_window_throws_the_pet_off_and_makes_it_dizzy() {
        for climbing in [true, false] {
            let mut env = env();
            let (mut pet, mut now) = climbing_a_window(&mut env);
            if !climbing {
                (pet, now) = (Pet::new(900.0, 400.0, 0.0, 17), 0.0);
                run(&mut pet, &mut now, 0.1, &env);
                assert_eq!(pet.attached_window(), Some(1));
            }
            let dizzy = shake_window(&mut pet, &mut now, &mut env, (3.0, 3.0, 150.0));
            assert!(dizzy, "climbing {climbing}: landed dizzy");
            assert_eq!(pet.y, env.ground_y, "climbing {climbing}: off the window");
        }
    }

    #[test]
    fn shaking_a_window_it_already_left_for_the_screen_edge_does_nothing() {
        let mut env = env();
        env.platforms = vec![climbed_window(0.0, 0.0)];
        let mut now = 0.0;
        let mut pet = Pet::new(900.0, 400.0, now, 17);
        run(&mut pet, &mut now, 0.1, &env);
        assert_eq!(pet.attached_window(), Some(1));
        pet.climb_wall(1.0, 200.0, &env, now);
        shake_window(&mut pet, &mut now, &mut env, (1.5, 3.0, 150.0));
        assert_eq!(pet.state(), states::CLIMB);
    }

    #[test]
    fn holds_on_while_a_window_is_moved_around_normally() {
        // 快速搬過去又搬回來、對位置時小幅來回：都抓得住。
        for motion in [(3.0, 0.8, 300.0), (3.0, 3.0, 25.0)] {
            let mut env = env();
            let mut now = 0.0;
            env.platforms = vec![climbed_window(0.0, 0.0)];
            let mut pet = Pet::new(900.0, 400.0, now, 17);
            run(&mut pet, &mut now, 0.1, &env);
            shake_window(&mut pet, &mut now, &mut env, motion);
            assert_eq!(pet.attached_window(), Some(1), "{motion:?}");
        }
    }

    #[test]
    fn climbs_from_one_window_up_to_a_higher_one() {
        let mut env = env();
        env.activity = Activity::Lively;
        env.platforms = vec![
            Platform {
                left: 300.0,
                right: 1500.0,
                y: 750.0,
                window: 1,
                window_left: 300.0,
                sides: (Some(1000.0), Some(1000.0)),
                bottom: 1000.0,
            },
            Platform {
                left: 900.0,
                right: 1300.0,
                y: 450.0,
                window: 2,
                window_left: 900.0,
                sides: (Some(800.0), Some(800.0)),
                bottom: 800.0,
            },
        ];
        let mut now = 0.0;
        let mut pet = Pet::new(500.0, 750.0, now, 17);
        let mut reached = false;
        for _ in 0..(900.0 / DT) as usize {
            now += DT as f64;
            pet.update(now, DT, &env);
            if pet.y == 450.0 && pet.state() != states::CLIMB {
                reached = true;
                break;
            }
        }
        assert!(reached, "climbed from the lower window onto the higher one");

        // 高的那個側邊只露到半空（離腳下超過一個身高，浮在半空或下半截被前面的視窗蓋住）：搆不到，不爬。
        env.platforms[1].sides = (Some(550.0), Some(550.0));
        let mut pet = Pet::new(500.0, 750.0, now, 17);
        for _ in 0..(900.0 / DT) as usize {
            now += DT as f64;
            pet.update(now, DT, &env);
            assert!(
                !(pet.state() == states::CLIMB && (pet.x == 900.0 || pet.x == 1300.0)),
                "climbed thin air up to a floating window"
            );
        }
    }

    #[test]
    fn climbs_the_screen_edge_then_leaps_off() {
        let mut env = env();
        env.activity = Activity::Lively;
        let mut now = 0.0;
        let mut pet = Pet::new(150.0, 1000.0, now, 17);
        let (mut climbed, mut highest, mut leapt_and_landed) = (false, f32::MAX, false);
        for _ in 0..(900.0 / DT) as usize {
            now += DT as f64;
            pet.update(now, DT, &env);
            if pet.state() == states::CLIMB {
                climbed = true;
                assert!(
                    pet.x == env.wall_left || pet.x == env.wall_right,
                    "feet stay on the wall"
                );
                assert!(pet.pose(now).climb.is_some());
                highest = highest.min(pet.y);
            } else if climbed && pet.y == env.ground_y && (env.min_x..=env.max_x).contains(&pet.x) {
                leapt_and_landed = true;
                break;
            }
        }
        assert!(
            climbed,
            "walked into a wall and climbed it at least once in 15 minutes"
        );
        assert!(
            highest <= env.ground_y - env.pet_height,
            "climbed at least one body height"
        );
        assert!(
            highest >= env.ceiling + env.pet_height,
            "kept room below the top of the screen"
        );
        assert!(
            leapt_and_landed,
            "leapt off and landed back on the floor inside the screen"
        );
    }

    #[test]
    fn clinging_to_the_wall_holds_the_climb_frame_instead_of_climbing_in_place() {
        let env = env();
        let mut now = 0.0;
        let mut pet = Pet::new(150.0, env.ground_y, now, 17);
        pet.start_demo(Demo::ClimbLeft, now, &env);
        let (mut rose, mut held) = (false, false);
        for _ in 0..(40.0 / DT) as usize {
            let y = pet.y;
            now += DT as f64;
            pet.update(now, DT, &env);
            if pet.state() != states::CLIMB {
                break;
            }
            let still = pet.pose(now).still;
            if pet.y >= y {
                assert!(
                    still,
                    "stopped or sliding on the wall at {y} but still climbing in place"
                );
                held = true;
            } else {
                rose |= !still;
            }
        }
        assert!(
            rose && held,
            "climbed up {rose}, then clung to the wall {held}"
        );
    }

    #[test]
    fn slides_down_the_wall_slowly_before_leaping_off() {
        let env = env();
        let mut now = 0.0;
        let mut pet = Pet::new(150.0, env.ground_y, now, 17);
        pet.start_demo(Demo::ClimbLeft, now, &env);
        let (mut top, mut speeds) = (env.ground_y, Vec::new());
        let mut was_climbing = false;
        for _ in 0..(40.0 / DT) as usize {
            let y = pet.y;
            let was_sliding = matches!(pet.mode, Mode::Slide { .. });
            now += DT as f64;
            pet.update(now, DT, &env);
            if matches!(pet.mode, Mode::Fall { .. }) {
                break;
            }
            top = top.min(pet.y);
            assert!(
                !(was_climbing && matches!(pet.mode, Mode::Cling { .. })),
                "stopped at the top instead of sliding right away"
            );
            was_climbing = matches!(pet.mode, Mode::Climb { .. });
            if was_sliding && matches!(pet.mode, Mode::Slide { .. }) {
                speeds.push((pet.y - y) / DT);
            }
        }
        assert!(
            matches!(pet.mode, Mode::Fall { .. }),
            "leapt off in the end"
        );
        assert!(
            env.ground_y - top >= env.pet_height * CLIMB_RISE_HEIGHTS.0,
            "climbed at least {} heights",
            CLIMB_RISE_HEIGHTS.0
        );
        assert!(
            (pet.y - slide_stop(&env)).abs() < 1.0,
            "slid all the way down before leaping (left from {})",
            pet.y
        );
        // 起步、停下都是慢的，中間才快。
        let fastest = speeds.iter().cloned().fold(0.0, f32::max);
        assert!(speeds.iter().all(|&v| v >= 0.0), "only slides down");
        assert!(
            speeds[0] < fastest / 4.0 && *speeds.last().unwrap() < fastest / 2.0,
            "eases in and out ({} → {fastest} → {})",
            speeds[0],
            speeds.last().unwrap()
        );
    }

    #[test]
    fn calm_never_climbs() {
        let mut env = env();
        env.activity = Activity::Calm;
        let mut now = 0.0;
        let mut pet = Pet::new(150.0, 1000.0, now, 17);
        for _ in 0..(600.0 / DT) as usize {
            now += DT as f64;
            pet.update(now, DT, &env);
            assert_ne!(pet.state(), states::CLIMB);
        }
    }

    #[test]
    fn stays_inside_an_allowed_area_standing_on_its_bottom_edge() {
        let mut env = env();
        env.activity = Activity::Lively;
        env.platforms = vec![
            Platform {
                left: 500.0,
                right: 900.0,
                y: 600.0,
                window: 1,
                window_left: 500.0,
                sides: (None, None),
                bottom: 1000.0,
            },
            Platform {
                left: 1300.0,
                right: 1600.0,
                y: 600.0,
                window: 2,
                window_left: 1300.0,
                sides: (None, None),
                bottom: 1000.0,
            },
        ];
        let area = Rect {
            left: 400.0,
            top: 300.0,
            right: 1000.0,
            bottom: 800.0,
        };
        env.confine_to(area);
        assert_eq!(
            env.platforms.len(),
            1,
            "window tops outside the area are not offered"
        );
        let mut now = 0.0;
        let mut pet = Pet::new(600.0, 800.0, now, 21);
        for _ in 0..(600.0 / DT) as usize {
            now += DT as f64;
            pet.update(now, DT, &env);
            assert!(
                (area.left..=area.right).contains(&pet.x) && pet.y <= area.bottom,
                "left the area at ({}, {})",
                pet.x,
                pet.y
            );
        }
        assert!(
            pet.y == area.bottom || pet.y == 600.0,
            "stands on the area's bottom edge or the window top inside it, y = {}",
            pet.y
        );
    }

    /// 活動範圍的頂與兩側都是看不見的牆：碰到就亮那一段，往上跳也不會飛出頂端。
    #[test]
    fn the_allowed_area_glows_where_the_pet_touches_its_top_and_sides() {
        let mut env = env();
        let area = Rect {
            left: 400.0,
            top: 650.0,
            right: 1000.0,
            bottom: 950.0,
        };
        env.confine_to(area);
        let (mut now, mut pet) = (0.0, Pet::new(600.0, 950.0, 0.0, 9));
        // 走到邊：撞到牆轉頭，那段亮起來；站在角落時腳下的底邊也一起亮。
        pet.start_demo(Demo::Walk { secs: 20.0 }, now, &env);
        let (mut side_glow, mut corner) = (false, false);
        for _ in 0..(20.0 / DT) as usize {
            now += DT as f64;
            pet.update(now, DT, &env);
            let lit = pet.glows(&env, now);
            let side = lit
                .iter()
                .any(|g| matches!(g, Glow::Wall { x, .. } if *x == area.left || *x == area.right));
            side_glow |= side;
            corner |= side
                && lit
                    .iter()
                    .any(|g| matches!(g, Glow::Floor { y, .. } if *y == area.bottom));
        }
        assert!(side_glow, "touching a side of the area lights it up");
        assert!(
            corner,
            "in a corner the side and the bottom light up together"
        );
        // 爬到頂：亮頂上那段。
        pet.start_demo(Demo::ClimbLeft, now, &env);
        let mut top_glow = false;
        for _ in 0..(10.0 / DT) as usize {
            now += DT as f64;
            pet.update(now, DT, &env);
            top_glow |= pet
                .glows(&env, now)
                .iter()
                .any(|g| matches!(g, Glow::Floor { y, .. } if *y == area.top));
            assert!(
                pet.y - env.pet_height >= area.top - 1.0,
                "head went through the top of the area at y = {}",
                pet.y
            );
        }
        assert!(
            top_glow,
            "climbing up to the top of the area lights up the top"
        );
    }

    /// 地上一塊禁止範圍：散步走過去會爬上去、從頂端走過，身體從來不會跑進去。
    #[test]
    fn climbs_over_a_forbidden_area_instead_of_walking_into_it() {
        let mut env = env();
        let block = Rect {
            left: 600.0,
            top: 850.0,
            right: 800.0,
            bottom: 1000.0,
        };
        env.blocks = vec![block];
        env.platforms = block_platforms(&env.blocks, env.ceiling, env.pet_height);
        let mut now = 0.0;
        let mut pet = Pet::new(450.0, 1000.0, now, 3);
        pet.start_demo(Demo::Walk { secs: 30.0 }, now, &env);
        let (mut climbed, mut on_top, mut beyond) = (false, false, false);
        for _ in 0..(40.0 / DT) as usize {
            now += DT as f64;
            pet.update(now, DT, &env);
            assert!(
                pet.block_at(pet.x, pet.y, &env).is_none() || pet.state() == states::CLIMB,
                "inside the forbidden area at ({}, {}) while {}",
                pet.x,
                pet.y,
                pet.state()
            );
            assert_eq!(
                !pet.glows(&env, now).is_empty(),
                pet.state() == states::CLIMB || (pet.y == block.top && pet.state() != states::FALL),
                "glows only along the forbidden area's edge and top (state {}, y {})",
                pet.state(),
                pet.y
            );
            climbed |= pet.state() == states::CLIMB;
            on_top |= pet.y == block.top;
            beyond |= on_top && pet.x > block.right && pet.y == env.ground_y;
        }
        assert!(
            climbed && on_top && beyond,
            "climbed {climbed}, walked on top {on_top}, got down the far side {beyond}"
        );
    }

    /// 禁止範圍貼著螢幕邊：翻過去也下不來，當成牆轉頭，不爬上去（不然老是困在範圍頂上）。
    #[test]
    fn turns_back_at_a_forbidden_area_that_reaches_the_screen_edge() {
        let mut env = env();
        let block = Rect {
            left: 1200.0,
            top: 850.0,
            right: env.wall_right,
            bottom: 1000.0,
        };
        env.blocks = vec![block];
        env.platforms = block_platforms(&env.blocks, env.ceiling, env.pet_height);
        let mut now = 0.0;
        let mut pet = Pet::new(1000.0, 1000.0, now, 3);
        pet.start_demo(Demo::Walk { secs: 30.0 }, now, &env);
        let mut bumped = false;
        for _ in 0..(40.0 / DT) as usize {
            now += DT as f64;
            pet.update(now, DT, &env);
            assert_ne!(pet.y, block.top, "climbed onto the area at x {}", pet.x);
            // 身體的邊碰到範圍就轉頭：那時中心離範圍還有半個身寬。
            bumped |= pet.x >= block.left - env.pet_half_width - 1.0 && pet.facing_left;
        }
        assert!(bumped, "walked up to the area and turned back");
    }

    #[test]
    fn chases_a_critter_and_pounces_at_it_but_not_when_calm() {
        let mut env = env();
        env.critter = Some((1200.0, 1000.0 - 1.25 * env.pet_height));
        let (mut now, mut pet) = (0.0, Pet::new(500.0, 1000.0, 0.0, 4));
        let mut pounced = false;
        for _ in 0..(10.0 / DT) as usize {
            now += DT as f64;
            pet.update(now, DT, &env);
            pounced |= pet.drain_happenings().contains(&Happening::Pounced);
        }
        assert!(
            pounced && (pet.x - 1200.0).abs() < env.pet_height,
            "ran under it and pounced: x = {}",
            pet.x
        );

        env.activity = Activity::Calm;
        let mut calm = Pet::new(500.0, 1000.0, now, 4);
        for _ in 0..(10.0 / DT) as usize {
            now += DT as f64;
            calm.update(now, DT, &env);
            assert!(
                !matches!(calm.mode, Mode::Chase { .. } | Mode::Pounce { .. }),
                "a calm pet stays put"
            );
        }
    }

    #[test]
    fn its_own_lunch_takes_longer_to_eat_than_a_snack() {
        for (meal, secs) in [(false, EAT_SECS), (true, MEAL_EAT_SECS)] {
            let mut env = env();
            env.item = Some(ItemView {
                x: 520.0,
                y: 1000.0,
                food: true,
                grounded: true,
                wanted: true,
                meal,
            });
            let (mut now, mut pet) = (0.0, Pet::new(500.0, 1000.0, 0.0, 4));
            let (mut started, mut ate) = (None, None);
            for _ in 0..(20.0 / DT) as usize {
                now += DT as f64;
                pet.update(now, DT, &env);
                if started.is_none() && pet.eating(now).is_some() {
                    started = Some(now);
                }
                if pet.drain_happenings().contains(&Happening::Ate) {
                    ate = Some(now);
                    break;
                }
            }
            let took = ate.unwrap() - started.unwrap();
            assert!(
                (took - f64::from(secs)).abs() < 0.1,
                "meal {meal}: took {took}s"
            );
        }
    }

    #[test]
    fn dropped_inside_a_forbidden_area_walks_out() {
        let mut env = env();
        env.blocks = vec![Rect {
            left: 400.0,
            top: 700.0,
            right: 900.0,
            bottom: 1000.0,
        }];
        let mut now = 0.0;
        let mut pet = Pet::new(500.0, 1000.0, now, 8);
        run(&mut pet, &mut now, 10.0, &env);
        assert!(
            pet.block_at(pet.x, pet.y, &env).is_none(),
            "still inside at x = {}",
            pet.x
        );
    }

    /// 輕輕晃、用力晃：離中間多遠（像素）。
    const LIGHT: f32 = 10.0;
    const HARD: f32 = 80.0;

    /// 滑鼠在 `center` 附近來回晃（每 0.15 秒換一次邊）。
    fn wiggle(center: f32, by: f32, now: f64) -> f32 {
        if (now / 0.15) as i64 % 2 == 0 {
            center - by
        } else {
            center + by
        }
    }

    #[test]
    fn only_comes_to_the_cursor_when_teased() {
        let mut env = env();
        env.cursor = Some((1000.0, 980.0));
        let (mut now, mut pet) = (0.0, Pet::new(700.0, 1000.0, 0.0, 5));
        // 滑鼠停在附近工作十分鐘：不會自己跑過去。
        for _ in 0..(600.0 / DT) as usize {
            now += DT as f64;
            pet.update(now, DT, &env);
            assert!(
                !matches!(pet.mode, Mode::Chase { .. } | Mode::Pounce { .. }),
                "came to a resting cursor at {now:.1}s"
            );
        }
        // 在旁邊輕輕晃（選字、對準東西）：不理。
        let mut pet = Pet::new(700.0, 1000.0, now, 5);
        for _ in 0..(30.0 / DT) as usize {
            now += DT as f64;
            env.cursor = Some((wiggle(1000.0, LIGHT, now), 980.0));
            pet.update(now, DT, &env);
            assert!(
                !matches!(pet.mode, Mode::Chase { .. } | Mode::Pounce { .. }),
                "came to a small wiggle at {now:.1}s"
            );
        }
        // 在牠旁邊用力晃：跑過去撲。
        let mut pet = Pet::new(700.0, 1000.0, now, 5);
        let mut pounced = false;
        for _ in 0..(30.0 / DT) as usize {
            now += DT as f64;
            env.cursor = Some((wiggle(1000.0, HARD, now), 980.0));
            pet.update(now, DT, &env);
            pounced |= matches!(pet.mode, Mode::Pounce { .. });
        }
        assert!(pounced, "teased → ran to the cursor and pounced");
        // 晃在頭頂老高的地方：搆不到，不追。
        let mut pet = Pet::new(700.0, 1000.0, now, 5);
        for _ in 0..(30.0 / DT) as usize {
            now += DT as f64;
            env.cursor = Some((wiggle(1000.0, HARD, now), 300.0));
            pet.update(now, DT, &env);
            assert!(
                !matches!(pet.mode, Mode::Chase { .. }),
                "a cursor high up the screen is out of reach"
            );
        }
    }

    #[test]
    fn shaking_the_cursor_on_the_screen_edge_lures_it_up_the_wall() {
        let mut env = env();
        // 站在注意得到的最遠處（跑過去要比追滑鼠的時限久）。
        let x = env.min_x + env.pet_height * TEASE_NOTICE_HEIGHTS - 1.0;
        let (mut now, mut pet) = (0.0, Pet::new(x, 1000.0, 0.0, 5));
        // 貼著左邊螢幕邊、離地四個身高，輕輕上下晃。
        let cy = 1000.0 - 4.0 * env.pet_height;
        let mut turned = None;
        for _ in 0..(30.0 / DT) as usize {
            now += DT as f64;
            env.cursor = Some((env.wall_left + 10.0, wiggle(cy, LIGHT, now)));
            pet.update(now, DT, &env);
            if matches!(pet.mode, Mode::Slide { side, .. } if side < 0.0) {
                turned = Some(pet.y);
                break;
            }
        }
        let y = turned.expect("climbed the left wall and started sliding down");
        assert!(
            (y - env.pet_height / 2.0 - cy).abs() < 50.0,
            "climbs up to the cursor (y {y}, cursor {cy})"
        );
    }

    #[test]
    fn shaking_the_cursor_on_a_window_side_lures_it_onto_the_window() {
        let mut env = env();
        env.platforms = vec![Platform {
            left: 900.0,
            right: 1400.0,
            y: 600.0,
            window: 7,
            window_left: 900.0,
            sides: (Some(1000.0), Some(1000.0)),
            bottom: 1000.0,
        }];
        let (mut now, mut pet) = (0.0, Pet::new(500.0, 1000.0, 0.0, 5));
        let mut on_top = false;
        for _ in 0..(30.0 / DT) as usize {
            now += DT as f64;
            env.cursor = Some((900.0, wiggle(800.0, LIGHT, now)));
            pet.update(now, DT, &env);
            if pet.y == 600.0 && pet.attached_window() == Some(7) {
                on_top = true;
                break;
            }
        }
        assert!(on_top, "climbed the window side onto its top");
    }

    #[test]
    fn rides_along_when_its_window_is_dragged() {
        let mut env = env();
        env.activity = Activity::Calm;
        let window = |dx: f32, dy: f32| {
            vec![Platform {
                left: 400.0 + dx,
                right: 900.0 + dx,
                y: 700.0 + dy,
                window: 7,
                window_left: 400.0 + dx,
                sides: (None, None),
                bottom: 1000.0,
            }]
        };
        env.platforms = window(0.0, 0.0);
        let mut now = 0.0;
        let mut pet = Pet::new(500.0, 700.0, now, 6);
        run(&mut pet, &mut now, 0.1, &env);
        let start_x = pet.x;
        // 視窗往右上拖了 200、往上 150，分好幾格移動。
        for i in 1..=10 {
            env.platforms = window(20.0 * i as f32, -15.0 * i as f32);
            run(&mut pet, &mut now, DT, &env);
        }
        assert_eq!(pet.y, 550.0, "stays on the window top as it rises");
        assert!(
            (pet.x - (start_x + 200.0)).abs() < 1.0,
            "carried 200px to the right, x = {}",
            pet.x
        );
        assert!(pet.drain_happenings().contains(&Happening::Riding));
    }

    #[test]
    fn runs_to_food_and_eats_it() {
        let mut env = env();
        env.item = Some(ItemView {
            x: 1200.0,
            y: 1000.0,
            food: true,
            grounded: true,
            wanted: true,
            meal: false,
        });
        let (mut now, mut pet) = (0.0, Pet::new(500.0, 1000.0, 0.0, 4));
        let mut ate = false;
        for _ in 0..(60.0 / DT) as usize {
            now += DT as f64;
            pet.update(now, DT, &env);
            ate |= pet.drain_happenings().contains(&Happening::Ate);
            if ate {
                break;
            }
        }
        assert!(ate, "ate the food");
        assert!(
            (pet.x - 1200.0).abs() <= env.pet_height * FETCH_REACH_HEIGHTS,
            "ate it where it lay, x = {}",
            pet.x
        );
    }

    #[test]
    fn kicks_a_ball_but_ignores_one_it_is_done_with() {
        let mut env = env();
        env.item = Some(ItemView {
            x: 700.0,
            y: 1000.0,
            food: false,
            grounded: true,
            wanted: true,
            meal: false,
        });
        let (mut now, mut pet) = (0.0, Pet::new(500.0, 1000.0, 0.0, 4));
        let mut kicked = None;
        for _ in 0..(30.0 / DT) as usize {
            now += DT as f64;
            pet.update(now, DT, &env);
            kicked = kicked.or(pet
                .drain_happenings()
                .into_iter()
                .find(|h| matches!(h, Happening::Kicked { .. })));
        }
        assert_eq!(
            kicked,
            Some(Happening::Kicked { dir: 1.0 }),
            "kicked it away from itself"
        );

        env.item = Some(ItemView {
            wanted: false,
            ..env.item.unwrap()
        });
        let mut pet = Pet::new(500.0, 1000.0, now, 4);
        for _ in 0..(30.0 / DT) as usize {
            now += DT as f64;
            pet.update(now, DT, &env);
            assert!(!matches!(pet.mode, Mode::Fetch { .. }));
        }
    }

    #[test]
    fn gives_up_on_food_it_cannot_reach() {
        let mut env = env();
        // 落在高高的視窗頂上（這個測試環境裡沒有那個平台，牠上不去）。
        env.item = Some(ItemView {
            x: 600.0,
            y: 400.0,
            food: true,
            grounded: true,
            wanted: true,
            meal: false,
        });
        let (mut now, mut pet) = (0.0, Pet::new(500.0, 1000.0, 0.0, 4));
        // 一看到就放棄，不在原地踏步好幾秒。
        run(&mut pet, &mut now, 0.2, &env);
        assert!(
            !matches!(pet.mode, Mode::Fetch { .. } | Mode::Eat),
            "gave up right away"
        );
        assert!(pet.ignore_item_until > now, "and stops trying for a while");
        assert!(
            pet.drain_happenings()
                .contains(&Happening::GaveUp { food: true }),
            "and says so"
        );
        // 有人把它拿起來丟到牠旁邊：馬上又去拿。
        pet.item_tossed();
        env.item = Some(ItemView {
            x: 600.0,
            y: 1000.0,
            food: true,
            grounded: true,
            wanted: true,
            meal: false,
        });
        let mut went = false;
        for _ in 0..(3.0 / DT) as usize {
            now += DT as f64;
            pet.update(now, DT, &env);
            went |= matches!(pet.mode, Mode::Fetch { .. } | Mode::Eat);
        }
        assert!(went, "went for the re-thrown food");
    }

    #[test]
    fn three_hard_throws_make_it_dizzy_after_landing() {
        let env = env();
        let mut now = 0.0;
        let mut pet = Pet::new(500.0, 1000.0, now, 6);
        let mut dizzy_after = Vec::new();
        for _ in 0..3 {
            throw_right(&mut pet, &mut now, &env);
            let mut dizzy = false;
            for _ in 0..(3.0 / DT) as usize {
                now += DT as f64;
                pet.update(now, DT, &env);
                dizzy |= matches!(pet.mode, Mode::Dizzy { .. });
            }
            dizzy_after.push(dizzy);
        }
        assert_eq!(dizzy_after, vec![false, false, true]);
        assert!(pet.drain_happenings().contains(&Happening::Dizzy));
    }

    #[test]
    fn a_click_sometimes_spins_instead_of_looking_around() {
        let click = |pet: &mut Pet, env: &Env, now: f64| {
            pet.input(Input::PointerDown { x: pet.x, y: 950.0 }, now, env);
            pet.input(Input::PointerUp, now, env);
            pet.state()
        };
        let env = env();
        let mut pet = Pet::new(500.0, 1000.0, 0.0, 3);
        let states: Vec<&str> = (0..50).map(|i| click(&mut pet, &env, i as f64)).collect();
        assert!(
            states.contains(&states::SPIN) && states.contains(&states::LOOK),
            "{states:?}"
        );
    }
}
