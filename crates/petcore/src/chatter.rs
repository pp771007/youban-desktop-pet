//! 桌寵講話：什麼時候講、講什麼。純邏輯，不碰 Win32；時間與時鐘由呼叫端餵進來（可以快轉測試）。
//!
//! 三種來源：
//! - 回應：被點、被摸、被甩、睡醒（`on`）
//! - 時間點：打招呼、午餐、下班、深夜……每天各一次（`tick`）
//! - 閒聊與休息提醒：使用者在電腦前時偶爾講一句；連續用電腦太久提醒起來動一動（`tick`）
//!
//! 一律有冷卻時間、最近講過的不重複；使用者不在電腦前時不對著空房間講話。

use std::collections::{HashSet, VecDeque};

use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime, Timelike, Weekday};
use petkit::config::Talk;
use serde::{Deserialize, Serialize};

use crate::behavior::{ClickedDuring, Emote, Happening};
use crate::critter::CritterKind;
use crate::decide;

/// 開機後等幾秒再打招呼（桌寵先出現、站穩）。
const GREET_DELAY_SECS: f64 = 3.0;
/// 自己開口（時間點、閒聊、休息提醒）之間至少隔多久。
const MIN_GAP_SECS: f64 = 45.0;
/// 回應使用者動作之間至少隔多久（不然每點一下都講）。
const REACT_GAP_SECS: f64 = 6.0;
const REACT_CHANCE_OFTEN: f32 = 0.6;
const REACT_CHANCE_SOMETIMES: f32 = 0.3;
/// 閒聊間隔（秒，隨機範圍）。
const IDLE_CHAT_OFTEN_SECS: (f32, f32) = (6.0 * 60.0, 12.0 * 60.0);
const IDLE_CHAT_SOMETIMES_SECS: (f32, f32) = (15.0 * 60.0, 30.0 * 60.0);
/// 使用者這麼久沒動電腦就不算「在電腦前」。
const PRESENT_SECS: f32 = 30.0;
/// 睡這麼久以上醒來才說「歡迎回來」。
const WELCOME_BACK_SECS: f32 = 15.0 * 60.0;
/// 戳：這段時間內點這麼多下就抗議。
const POKE_WINDOW_SECS: f64 = 8.0;
const POKES_TO_COMPLAIN: usize = 5;
/// 放手時快過這個（DIP/秒）才算「被甩出去」，輕輕放下不算。
const THROW_SPEED_DIP: f32 = 1200.0;
/// 休息提醒：中間離開這麼久算休息過了，連續使用時間重新算（多久提醒一次在設定裡）。
const BREAK_SECS: f32 = 5.0 * 60.0;
/// 「一天」從清晨四點算起：半夜一點還沒睡算前一天的深夜，不會再打一次招呼。
const DAY_STARTS_HOUR: i64 = 4;
/// 泡泡顯示多久：基本時間＋每個字，再設上限。
const SHOW_BASE_SECS: f32 = 2.2;
const SHOW_PER_CHAR_SECS: f32 = 0.12;
const SHOW_MAX_SECS: f32 = 7.0;

const MORNING: &[&str] = &[
    "早安！今天也一起加油吧",
    "早安～睡得好嗎？",
    "早！先喝杯水再開始吧",
    "早安～今天也請多指教喔",
    "早呀！我已經醒好久了耶",
    "早安！一起元氣滿滿吧～",
    "早～外面天氣好嗎？",
];
const MONDAY_MORNING: &[&str] = &[
    "星期一早安！慢慢來就好",
    "早安～新的一週開始了",
    "星期一了，我陪你一起撐～",
    "早安！這週也一起加油喔",
];
const DAY_OFF: &[&str] = &[
    "今天放假！好好休息吧",
    "放假還來看我，好開心",
    "假日愉快～",
    "放假耶！今天想做什麼？",
    "假日也要睡飽飽喔～",
];
const NOON: &[&str] = &[
    "午安！吃飽了嗎？",
    "午安～",
    "午安～記得吃飯喔",
    "中午好！休息一下吧",
    "午安！上午過得好嗎？",
];
const AFTERNOON: &[&str] = &[
    "下午好！",
    "嗨～下午也要打起精神喔",
    "下午了，喝口水吧～",
    "下午也陪著你喔～",
    "下午好～我有點想睡覺耶",
];
const EVENING: &[&str] = &[
    "晚上好～今天過得怎麼樣？",
    "晚上好！我好想你喔～",
    "晚上好～吃晚餐了嗎？",
    "晚上了，放鬆一下吧～",
    "晚上好！我等你好久了耶",
];
const LATE_NIGHT: &[&str] = &[
    "這麼晚了還在忙呀？",
    "夜貓子你好",
    "深夜好～我陪你熬一下",
    "還沒睡嗎？我也還醒著喔",
    "忙完就快去睡喔～",
];

const WELCOME_BACK: &[&str] = &[
    "你回來了！",
    "歡迎回來～",
    "等你好久了",
    "啊，你回來了！我剛剛睡得好香",
    "好想你喔！",
    "你去哪裡了呀？",
    "等到你了！",
    "終於回來了～",
    "我有乖乖看家喔",
    "你不在的時候好無聊耶",
    "回來就好～",
];
const CLICKED: &[&str] = &[
    "嗯？",
    "找我嗎？",
    "怎麼了？",
    "嘿！",
    "在這裡～",
    "叫我嗎？",
    "有什麼事嗎～",
    "我在聽喔",
    "嗯嗯？",
    "你點到我了耶",
    "想跟我玩嗎？",
    "嘿嘿，被你發現了",
    "我一直都在喔～",
    "要我幫忙嗎？",
    "嗨嗨～",
    "怎麼啦？想我了嗎",
    "我剛剛在發呆耶",
    "看我看我～",
    "在喔在喔！",
];
/// 早上（`PartOfDay::Morning`）點牠。
const MORNING_CLICKED: &[&str] = &[
    "早～找我嗎？",
    "我還沒完全醒耶～",
    "一大早就來找我，好開心",
    "早安～今天要做什麼？",
    "嗯？早餐吃了嗎？",
    "早上好有精神喔～",
    "早呀～",
    "伸個懶腰～嗯～好了！",
];
/// 深夜（`PartOfDay::Late`）點牠。
const LATE_CLICKED: &[&str] = &[
    "這麼晚還找我玩呀？",
    "你也是夜貓子嗎？",
    "嗯…有點睏了…",
    "噓，小聲一點～",
    "我陪你熬夜～",
    "還不睡嗎？",
    "夜深了耶～",
    "再一下下就要去睡喔",
    "晚上好安靜喔～",
    "星星都出來了吧？",
];
/// 睡覺、打瞌睡的時候被點。
const DROWSY_CLICKED: &[&str] = &[
    "嗯…再睡五分鐘…",
    "呼…誰叫我？",
    "我才沒有在睡覺…",
    "揉揉眼睛…怎麼了？",
    "被你吵醒了啦～",
    "嗯…剛剛夢到你耶",
    "好睏喔…",
    "啊！我醒著我醒著！",
    "讓我再瞇一下下嘛～",
];
/// 點心吃到一半被點（會停下來，點心還在原地）。
const EATING_CLICKED: &[&str] = &[
    "等一下，我還沒吃完啦～",
    "嘴巴裡還有東西耶～",
    "你也想吃嗎？",
    "吃東西的時候不要鬧我嘛～",
    "嗯嗯…嚼嚼…",
    "我的點心還在那邊喔～",
    "點心不會跑掉吧？",
];
const POKED: &[&str] = &[
    "不要一直戳我啦！",
    "好啦好啦，我在這",
    "會癢啦～",
    "再戳我要生氣囉！",
    "哼，不理你了～",
    "戳上癮了喔？",
    "好癢好癢，停下來啦～",
    "我又不是按鈕啦！",
    "你是不是很無聊呀？",
    "嗚…被戳扁了啦",
];
const PETTED: &[&str] = &[
    "好舒服～",
    "嘿嘿",
    "再摸一下",
    "最喜歡你了",
    "我最喜歡被你摸頭了",
    "再多摸一下下～",
    "嘿嘿，好幸福喔",
    "被摸摸好開心～",
    "你的手好溫暖",
    "我要融化了～",
    "摸摸頭會變聰明嗎？",
    "我會乖乖的～",
    "你最會摸了",
    "整隻都放鬆了～",
];
const THROWN: &[&str] = &[
    "哇啊啊——",
    "飛起來了！",
    "呀——",
    "哇～好高！",
    "咻——",
    "救命呀——",
    "我飛走囉——",
    "接住我啦！",
];
const DIZZY: &[&str] = &[
    "頭好暈…",
    "不要再丟了啦…",
    "世界在轉圈圈…",
    "眼睛冒星星了…",
    "我站不穩了啦…",
    "讓我緩一下…",
    "轉轉轉…停不下來…",
    "嗚，下次輕一點嘛…",
];
const ATE: &[&str] = &[
    "好好吃！",
    "謝謝招待～",
    "還有嗎？",
    "嗯～好香",
    "好吃到想轉圈圈～",
    "謝謝你餵我！",
    "嗯嗯，再一口～",
    "這個我最喜歡了！",
    "吃飽飽，好幸福～",
    "下次也要給我喔～",
    "你最好了！",
    "嚼嚼嚼～好好吃",
];
const KICKED: &[&str] = &[
    "看我的！",
    "接球～",
    "好好玩！",
    "射門！",
    "看我的厲害～",
    "球球等我！",
    "再來再來！",
    "飛好遠喔！",
    "嘿咻！",
    "我最會玩球了～",
];
/// 搆不到放棄了：順便講使用者可以怎麼幫（拿起來丟近一點）。
const GAVE_UP_FOOD: &[&str] = &[
    "點心好遠喔，丟近一點給我嘛～",
    "搆不到啦…可以幫我拿過來嗎？",
    "嗚，那個點心我過不去耶～",
];
const GAVE_UP_BALL: &[&str] = &[
    "球跑太遠了啦，丟回來給我～",
    "搆不到球球…幫我拿一下嘛",
    "那邊我過不去耶，球丟近一點啦～",
];
/// 自己的便當（中午自己拿出來吃，不是使用者餵的）：拿出來、吃完。
const BENTO_START: &[&str] = &[
    "便當時間到囉～",
    "開動囉～今天的便當有煎蛋耶！",
    "我自己帶便當喔～",
    "肚子餓了，來吃便當～",
];
const BOX_START: &[&str] = &[
    "嘿嘿，躲進箱子裡～",
    "箱子好舒服喔～",
    "你找不到我～",
    "我是箱子裡的寶物喔～",
];
const CLONES_START: &[&str] = &[
    "分身術！",
    "變出好多個我～",
    "猜猜哪個是真的我～",
    "嘿！我變出分身了～",
];
const BENTO_EATEN: &[&str] = &[
    "吃飽飽～",
    "自己的便當最好吃了～",
    "嗝～好飽喔",
    "吃飽了，下午也有力氣囉！",
];
/// 幫我決定：交給牠（攤在地上撲／丟進紙箱）、聞紙條、重抽第一次／第二次／第三次以上、就這個、收掉、被拎走。
const DECIDE_START: &[&str] = &[
    "交給我～",
    "我來幫你選！",
    "嘿嘿，看我的～",
    "讓我想想喔～",
    "好難喔…不過我會選的～",
    "選擇困難嗎？有我在～",
    "包在我身上囉～",
];
const DECIDE_START_BOX: &[&str] = &[
    "丟進箱子裡，我來抽～",
    "抽籤時間到囉～",
    "等我一下，我去箱子裡找～",
    "搖一搖、搖一搖～",
    "不准偷看喔，我要抽囉～",
    "手伸進去囉～抽哪張好呢",
];
const DECIDE_SNIFF: &[&str] = &[
    "嗯…",
    "這張好像不錯…",
    "聞聞看～",
    "是這張嗎…？",
    "這張香香的耶…",
    "嗯～再想一下…",
    "這張…先記起來～",
    "唔，好難選喔…",
];
const DECIDE_REROLL_FIRST: &[&str] = &[
    "不是叫我決定嗎～",
    "咦？不喜歡這個喔～",
    "好吧，我再抽一次～",
    "原來你不想要這個呀～",
];
const DECIDE_REROLL_AGAIN: &[&str] = &[
    "好啦好啦，再一次～",
    "這次要聽我的喔～",
    "又不要喔？好啦～",
    "最後一次了喔…大概啦～",
];
const DECIDE_REROLL_MANY: &[&str] = &[
    "你心裡早就有答案了吧～",
    "嘿嘿，其實你已經想好了對不對～",
    "你是不是在等某一張出現呀～",
    "我看出來囉，你想要的不是這個～",
];
const DECIDE_ACCEPT: &[&str] = &[
    "好耶～就這麼決定囉！",
    "選得好～",
    "嘿嘿，我很會選吧～",
    "聽我的準沒錯～",
    "決定好了，好輕鬆喔～",
    "下次也交給我喔～",
];
const DECIDE_CANCEL: &[&str] = &[
    "不選了嗎～好吧～",
    "那下次再幫你選喔～",
    "你自己想好了嗎？那就好～",
    "好～紙條我先收起來囉",
];
const DECIDE_INTERRUPTED: &[&str] = &[
    "抽到一半被抓走了啦～要選再叫我喔",
    "咦？還沒選好耶～再叫我一次嘛",
    "哇，我的紙條～要選再叫我喔",
];
/// 打開的紙條：答案上面那句；問「要不要」時答案寫成這幾種。
const DECIDE_CAPTION: &[&str] = &[
    "就決定是…",
    "我抽到的是…",
    "答案是…",
    "選這個吧…",
    "鏘鏘～是…",
];
const DECIDE_YES: &[&str] = &["要！", "要啊～", "當然要！", "要喔～", "好啊～"];
const DECIDE_NO: &[&str] = &[
    "不要～",
    "先不要好了～",
    "今天先不要～",
    "下次再說～",
    "算了吧～",
];
/// 小蟲飛來、撲牠、飛走。
const BUTTERFLY_SEEN: &[&str] = &["有蝴蝶耶！", "蝴蝶等等我～", "好漂亮的蝴蝶喔～"];
const DRAGONFLY_SEEN: &[&str] = &["是蜻蜓！", "蜻蜓飛好快喔～", "蜻蜓你停下來嘛～"];
const BEE_SEEN: &[&str] = &[
    "嗡嗡嗡～是小蜜蜂！",
    "小蜜蜂你好～",
    "蜜蜂蜜蜂，你要去採蜜嗎？",
];
const POUNCED: &[&str] = &["嘿！", "差一點點！", "抓到了…咦？"];
const CRITTER_GONE: &[&str] = &["飛走了…", "下次一定抓到你！", "掰掰～下次再來玩喔"];
const RIDING: &[&str] = &[
    "哇～坐車車！",
    "要載我去哪裡？",
    "搖搖晃晃的～",
    "慢一點啦！",
    "風好舒服～",
    "再快一點也可以喔！",
    "好高喔，看得好遠～",
    "叭叭～出發囉！",
    "抓緊抓緊～",
    "這是我的專屬座位耶",
];

/// 自動更新要換新版、桌寵消失十幾秒之前講的：讓人知道牠是去更新、等一下就回來，不是當掉。
/// 換桌寵：新的那隻彈出來後講的第一句。
const ARRIVED: &[&str] = &[
    "換我來陪你囉～",
    "我來啦！接下來換我陪你喔～",
    "嘿嘿，輪到我上場了耶～",
    "被你選到了，好開心喔！",
    "登場！請多多指教喔～",
    "換班時間到～交給我吧！",
];
/// 換上的這隻有名字時。
const NAMED_ARRIVED: &[&str] = &["{name}來囉～換我陪你！", "我是{name}，請多多指教喔～"];
const UPDATE_LEAVING: &[&str] = &[
    "我去換新衣服囉～等我一下下！",
    "要變得更厲害了！馬上回來喔～",
    "嘿咻～我去升級一下，不要走開喔！",
    "咻——去更新一下下，很快就回來～",
    "等我一下下喔，我去變身成新版！",
    "新版本來了耶！我去換一下下～",
    "閉上眼睛數到十，我就回來囉～",
    "暫時離開一下下～不是不見了喔！",
    "去充電升級中～等等見囉！",
    "掰掰一下下～換好新版就回來找你！",
    "我去洗香香換新版囉～馬上回來！",
    "躲起來偷偷變新版～等我喔！",
];
/// `{m}` 換成連續使用的分鐘數。
const REST: &[&str] = &[
    "已經連續用電腦 {m} 分鐘了，起來走走吧",
    "{m} 分鐘沒休息了，喝口水、伸個懶腰吧",
    "眼睛累了吧？看看遠方休息一下",
    "{m} 分鐘了耶，站起來伸展一下吧～",
    "坐好久囉，起來動一動嘛",
    "休息一下，我在這裡等你回來喔～",
];
/// 什麼時候都能講的閒聊；只適合某個時段、上班日或放假的放在下面幾組（`idle_lines` 混在一起）。
const IDLE_CHAT: &[&str] = &[
    "要記得喝水喔",
    "我在這裡陪你",
    "嗯～有點無聊",
    "你在忙什麼呀？",
    "放輕鬆，慢慢來",
    "累了就休息一下吧",
    "哼哼哼～♪",
    "肚子有點餓…",
    "你喜歡吃什麼呀？",
    "如果我會泡茶就好了",
    "跟你在一起好安心",
    "有你在，我一點都不無聊",
    "謝謝你每天陪我",
    "不管多忙，我都在這裡",
    "今天有什麼開心的事嗎？",
    "我會乖乖待著不吵你",
    "要不要一起發呆？",
    "加油加油～我幫你打氣",
    "如果有點心就好了…",
    "好想出去玩喔",
    "打個哈欠～哈～",
    "你有好好吃飯嗎？",
    "肩膀酸不酸呀？",
    "記得眨眨眼睛喔",
    "我在練習發呆，很厲害吧",
    "嘿，看這邊～",
    "我會一直在這裡的",
    "慢慢做也沒關係喔",
    "噓…我在偷懶",
    "我很喜歡待在這裡耶",
    "伸個懶腰～嗯～",
    "等你忙完陪我玩好不好？",
    "手會不會冷呀？",
    "看螢幕好久了，眨眨眼吧",
];
/// 白天（早上到下午）才講。
const DAYTIME_CHAT: &[&str] = &[
    "好想曬太陽",
    "我有點想睡午覺…",
    "今天也是好日子～",
    "今天已經過一半了耶",
    "下午茶時間快到了嗎？",
];
/// 晚上（`PartOfDay::Evening`）才講。
const EVENING_CHAT: &[&str] = &[
    "晚餐吃了嗎？",
    "晚上要好好放鬆喔",
    "今天過得好快喔",
    "晚上是我最有精神的時候～",
    "等一下要看什麼節目嗎？",
];
/// 深夜（`PartOfDay::Late`）才講。
const LATE_CHAT: &[&str] = &[
    "夜深了，好安靜喔",
    "月亮出來了嗎？",
    "我有點睏了…",
    "熬夜的話明天會很累喔",
    "大家都睡了，只剩我們耶",
    "宵夜不要吃太多喔～",
    "螢幕好亮，眼睛還好嗎？",
    "再陪你一下下就去睡吧",
];
/// 上班日才講（看辦公日曆）。
const WORKDAY_CHAT: &[&str] = &[
    "今天也辛苦了",
    "偷偷看你工作～",
    "你今天看起來好認真耶",
    "做得很好了，別太累",
    "工作順利嗎？",
    "忙完這個就休息一下吧",
];
/// 放假才講。
const DAY_OFF_CHAT: &[&str] = &[
    "放假就是要耍廢～",
    "今天不用上班，好好玩喔",
    "假日想去哪裡玩？",
    "放假也陪我一下嘛～",
    "難得放假，好好放鬆吧～",
    "放假的時候時間過好快喔",
];
/// 取了名字才會講、用名字自稱的閒聊；`{name}` 換成名字。
const NAMED_IDLE_CHAT: &[&str] = &[
    "{name}肚子有點餓了～",
    "{name}想被摸摸頭～",
    "{name}今天也會乖乖陪你喔",
    "嘿嘿，{name}在這裡喔～",
    "{name}最喜歡你了～",
    "{name}在偷偷看你喔～",
    "{name}好無聊，陪我玩嘛～",
    "{name}會幫你加油的！",
    "{name}今天也很乖喔",
    "{name}在這裡守護你～",
    "{name}有點想睡覺了…",
    "{name}在發呆中～",
];
/// 設了怎麼叫使用者才會講、叫使用者名字的閒聊；`{user}` 換成那個稱呼。
const USER_IDLE_CHAT: &[&str] = &[
    "{user}，你在忙什麼呀？",
    "{user}～看這邊！",
    "{user}，記得休息喔",
    "最喜歡{user}了～",
    "{user}，陪我玩一下嘛～",
    "有{user}在真好～",
    "{user}，喝口水吧～",
    "{user}今天也要開心喔～",
];
/// 不知道外面天氣時才問（天氣功能開著、抓得到天氣就改講下面那幾組）。
const ASK_WEATHER_CHAT: &[&str] = &["外面天氣好嗎？"];
/// 天氣功能抓到的「現在」的天氣：有這個就不講季節話（季節話會跟實際天氣打架：十月也可能很熱）。
const RAIN_CHAT: &[&str] = &[
    "外面在下雨耶，好想窩著～",
    "下雨了，出門記得帶傘喔",
    "聽雨聲好好睡喔～",
    "雨滴滴答答的，好有氣氛～",
];
const THUNDER_CHAT: &[&str] = &[
    "打雷了！我有點怕怕…",
    "外面在打雷耶，有你在旁邊就不怕了",
    "轟隆隆～雷好大聲喔",
];
const SNOW_CHAT: &[&str] = &["外面在下雪耶！好想去玩～", "下雪了！好冷好冷～"];
const FOG_CHAT: &[&str] = &["外面霧霧的耶～", "起霧了，出門要小心喔"];
const SUNNY_CHAT: &[&str] = &[
    "外面太陽好大耶～",
    "天氣好好，好想出去曬太陽",
    "今天的陽光好舒服喔～",
];
const HOT_CHAT: &[&str] = &[
    "好熱喔～我快融化了",
    "今天好熱，多喝水喔",
    "好想吃冰喔～",
    "熱到不想動了…",
];
const COLD_CHAT: &[&str] = &[
    "好冷喔，你有穿暖嗎？",
    "手冷冷的，喝杯熱的吧",
    "冷到我縮成一團了",
    "好想吃火鍋喔～",
];

/// 閒聊時混進去的季節話（月份照臺灣的天氣分）。
const SPRING_CHAT: &[&str] = &[
    "春天到了，花開了嗎？",
    "天氣變暖和了～",
    "這個季節常下雨，出門帶把傘喔～",
    "春天好舒服，想出去走走",
    "春天容易想睡覺耶～",
];
const SUMMER_CHAT: &[&str] = &[
    "好熱喔～我快融化了",
    "夏天要多喝水喔",
    "好想吃冰喔～",
    "夏天出門記得防曬喔",
    "熱到不想動了…",
];
const AUTUMN_CHAT: &[&str] = &[
    "秋天了，風涼涼的～",
    "秋天好適合睡覺喔～",
    "早晚變涼了，多穿一件喔",
    "秋高氣爽～心情好好",
];
const WINTER_CHAT: &[&str] = &[
    "好冷喔，你有穿暖嗎？",
    "冬天好想窩在被窩裡～",
    "手冷冷的，喝杯熱的吧",
    "好想吃火鍋喔～",
    "冷到我縮成一團了",
    "記得多穿一點喔～",
];
/// 國定假日當天講一次：(辦公日曆的名稱裡有這幾個字, 台詞)。
/// 紀念傷痛或太正式的日子（和平紀念日、清明節、光復節、行憲紀念日）不列，那天照常閒聊。
const FESTIVALS: &[(&str, &[&str])] = &[
    (
        "開國紀念日",
        &[
            "新年快樂！今年也請多指教喔～",
            "元旦快樂～新的一年一起加油吧！",
        ],
    ),
    (
        "小年夜",
        &["明天就是除夕了耶～", "小年夜～年味越來越濃了！"],
    ),
    (
        "除夕",
        &["除夕快樂！記得吃年夜飯喔～", "今天是除夕耶，要守歲嗎？"],
    ),
    (
        "春節",
        &[
            "新年快樂！恭喜發財～",
            "過年好～紅包拿了嗎？",
            "新年快樂，今年也要一起喔～",
        ],
    ),
    (
        "兒童節",
        &["兒童節快樂！我也想過兒童節～", "今天大家都是小朋友喔～"],
    ),
    (
        "勞動節",
        &["勞動節快樂！平常辛苦了～", "勞動節耶，今天好好休息吧"],
    ),
    (
        "端午節",
        &["端午節快樂！吃粽子了嗎？", "端午節～我想看划龍舟！"],
    ),
    (
        "中秋節",
        &[
            "中秋節快樂！今晚月亮好圓吧？",
            "中秋節耶，要烤肉還是吃月餅？",
        ],
    ),
    ("教師節", &["教師節快樂～謝謝老師們！", "今天是教師節耶～"]),
    (
        "國慶日",
        &["國慶日快樂！今天放假耶～", "國慶日～晚上有煙火嗎？"],
    ),
];
/// 不放假、辦公日曆裡沒有的節日：(月, 日, 台詞)。跟國定假日撞在同一天時以國定假日為準
/// （12/25 的行憲紀念日不在 `FESTIVALS`，照樣講聖誕節）。
const DATED_FESTIVALS: &[(u32, u32, &[&str])] = &[
    (
        2,
        14,
        &[
            "情人節快樂～我最喜歡你了！",
            "今天是情人節耶，有收到巧克力嗎？",
        ],
    ),
    (
        8,
        8,
        &["父親節快樂！記得跟爸爸說聲謝謝喔～", "今天是父親節耶～"],
    ),
    (
        10,
        31,
        &[
            "萬聖節快樂！不給糖就搗蛋喔～",
            "今天是萬聖節，我要扮成什麼好呢？",
        ],
    ),
    (12, 24, &["平安夜快樂～", "今天是平安夜耶，有交換禮物嗎？"]),
    (12, 25, &["聖誕節快樂！", "聖誕快樂～聖誕老公公有來嗎？"]),
    (
        12,
        31,
        &["今天是跨年夜耶！", "今年最後一天了，謝謝你一直陪我～"],
    ),
];
/// 母親節：五月第二個星期日。
const MOTHERS_DAY: &[&str] = &["母親節快樂！記得跟媽媽說聲謝謝喔～", "今天是母親節耶～"];
const NAME_SLOT: &str = "{name}";
const USER_SLOT: &str = "{user}";
/// 閒聊時改用名字自稱、叫使用者名字的機率：偶爾才講才可愛，太常會膩。
const NAMED_CHAT_CHANCE: f32 = 0.25;
const USER_CHAT_CHANCE: f32 = 0.2;

/// 剛被取好名字時說的話。
pub fn named_line(name: &str) -> String {
    format!("我叫{name}囉～謝謝你幫我取名字！")
}

/// 閒聊裡夾著講的功能小提示，讓人知道有這些功能（`pet` 是現在這隻的代號）。
/// 只講現在用得到的：快捷鍵照使用者設的鍵念、沒設鍵的不講；已經做過的（取了名字）不講。
/// 關著的功能一律不提：使用者自己關掉的，再提只是雜訊。
pub fn feature_tips(config: &petkit::config::Config, pet: &str) -> Vec<String> {
    let f = &config.features;
    let mut tips: Vec<String> = [
        "刪不掉的檔案可以拖過來餵我吃喔，我幫你咬咬看～",
        "不要的檔案拖到我身上，我一口吃掉～吃錯了還能吐回來喔",
        "想知道等一下要做什麼，點我一下我就告訴你～",
        "滑鼠在我頭上左右晃一晃，就是在摸摸頭喔～嘿嘿",
        "午餐不知道吃什麼？右鍵點我選「幫我決定」，我幫你抽～",
        "對我按右鍵可以餵我點心耶…我只是說說而已啦～",
    ]
    .map(str::to_owned)
    .to_vec();
    let mut add = |on: bool, line: &str| {
        if on {
            tips.push(line.to_owned());
        }
    };
    add(
        config.given_name(pet).is_none(),
        "我還沒有名字耶～到設定裡幫我取一個好不好",
    );
    add(
        config.user_name().is_none(),
        "我還不知道要怎麼叫你耶，到設定裡告訴我嘛～",
    );
    add(f.focus, "要專心的時候，右鍵開始「專注」，我安靜陪你～");
    add(
        f.reminders,
        "有什麼要記得的，到設定的提醒頁跟我說，時間到我叫你～",
    );
    add(f.reminders, "生日、紀念日告訴我，我幫你記著喔～");
    add(
        f.workspaces,
        "常一起開的那幾個視窗，存成工作區就能一次叫回來喔～",
    );
    let keyed = [
        (
            f.snip,
            config.snip_key,
            "按 {key} 可以截圖喔，框好還能畫箭頭、打馬賽克～",
        ),
        (
            f.snip,
            config.pin_key,
            "截好的圖按 {key} 可以釘在螢幕上，對照東西超方便～",
        ),
        (
            f.clicker,
            config.clicker_key,
            "要一直點同一個地方嗎？滑鼠放好按 {key}，我幫你連點～",
        ),
    ];
    for (on, key, line) in keyed {
        if let Some(key) = key.filter(|_| on) {
            tips.push(line.replace("{key}", &key.to_string()));
        }
    }
    tips
}

/// 點牠問「等一下有什麼事」時講休息提醒（`Chatter::rest_ahead` 的兩個秒數、多久提醒一次）：
/// 已經坐超過提醒的時間（提醒過了還沒起來）就直接叫人起來，不然講還要多久；坐超過一分鐘才講坐了多久。
/// 回傳框上的（那句話, 上面那行小字）：小字平常是下次提醒的時間 `next_at`；
/// 叫人起來時改寫連續用了多久（寫時間像是還可以再坐到那時候）。
pub fn rest_ahead_line(
    left_secs: f64,
    used_secs: f64,
    every_secs: f64,
    next_at: String,
) -> (String, String) {
    let used = (used_secs / 60.0).floor() as i64;
    if used_secs >= every_secs {
        return (
            "坐好久囉，起來動一動嘛～".to_owned(),
            format!("連續用電腦 {used} 分鐘"),
        );
    }
    let left = (left_secs / 60.0).ceil() as i64;
    let soon = format!("再 {left} 分鐘就該起來動一動囉～");
    let line = if used >= 1 {
        format!("已經連續用電腦 {used} 分鐘了，{soon}")
    } else {
        soon
    };
    (line, next_at)
}

/// 陪伴天數紀念日說的話（第一天是初次見面）；取了名字就報上名字。
pub fn milestone_line(days: u32, name: Option<&str>) -> String {
    match (days, name) {
        (1, None) => "初次見面，請多指教！".to_owned(),
        (1, Some(n)) => format!("我是{n}，初次見面，請多指教～"),
        (_, None) => format!("我們一起過了 {days} 天了！謝謝你一直陪著我"),
        (_, Some(n)) => format!("{n}陪你 {days} 天了！謝謝你一直陪著我～"),
    }
}

/// 每天一次、在某段時間內講的話。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Moment {
    Lunch,
    Snack,
    OffWork,
    Friday,
    Late,
    /// 國定假日（`FESTIVALS`）。
    Festival,
}

struct MomentRule {
    moment: Moment,
    /// (時, 分)；`from` 比 `to` 晚代表跨過午夜。
    from: (u32, u32),
    to: (u32, u32),
    workday_only: bool,
    weekday: Option<Weekday>,
    lines: &'static [&'static str],
}

const MOMENTS: &[MomentRule] = &[
    MomentRule {
        moment: Moment::Lunch,
        from: (11, 45),
        to: (12, 30),
        workday_only: false,
        weekday: None,
        lines: &[
            "快中午了，今天想吃什麼？",
            "肚子咕嚕咕嚕叫了，去吃飯吧",
            "午餐時間到囉～",
            "吃飽才有力氣喔！",
        ],
    },
    MomentRule {
        moment: Moment::Snack,
        from: (15, 0),
        to: (15, 40),
        workday_only: false,
        weekday: None,
        lines: &[
            "下午三點了，來點點心吧",
            "休息一下，喝杯飲料？",
            "點心時間～你想吃什麼？",
            "下午容易累，吃點東西吧～",
        ],
    },
    MomentRule {
        moment: Moment::Friday,
        from: (16, 0),
        to: (17, 30),
        workday_only: true,
        weekday: Some(Weekday::Fri),
        lines: &[
            "明天就放假了！",
            "星期五了，再撐一下下",
            "週末快到了耶！",
            "再一下下就放假囉～",
        ],
    },
    MomentRule {
        moment: Moment::OffWork,
        from: (17, 55),
        to: (18, 40),
        workday_only: true,
        weekday: None,
        lines: &[
            "下班時間到了！今天辛苦了",
            "可以下班了嗎？",
            "時間到囉，該收工了～",
            "今天也好棒，可以下班囉！",
        ],
    },
    MomentRule {
        moment: Moment::Late,
        from: (23, 0),
        to: (3, 0),
        workday_only: false,
        weekday: None,
        lines: &[
            "已經很晚了，早點休息吧",
            "熬夜對身體不好喔",
            "好晚了，我也想睡了…",
            "明天再做也可以喔～",
        ],
    },
];

impl MomentRule {
    fn matches(&self, clock: NaiveDateTime, workday: bool) -> bool {
        if (self.workday_only && !workday) || self.weekday.is_some_and(|w| w != clock.weekday()) {
            return false;
        }
        let m = clock.hour() * 60 + clock.minute();
        let (from, to) = (self.from.0 * 60 + self.from.1, self.to.0 * 60 + self.to.1);
        if from <= to {
            (from..to).contains(&m)
        } else {
            m >= from || m < to
        }
    }
}

/// 要講的一句話。
#[derive(Debug, Clone, PartialEq)]
pub struct Say {
    pub text: String,
    pub emote: Option<Emote>,
    /// 泡泡要顯示幾秒。
    pub secs: f32,
    /// 回應使用者剛做的事（戳、摸、拖、畫好範圍、開始專注）：專注中照講。
    /// `false` = 自己找話講（閒聊、功能的通知），專注中一律不講。桌寵所有的話都從 `App::say` 出去，
    /// 那裡只看這個欄位決定；故意不給預設值，新加的每一句都得自己選一邊。
    pub reply: bool,
}

/// 每次問「要不要講話」時的環境。
pub struct Ctx {
    pub now: f64,
    pub clock: NaiveDateTime,
    /// 整台電腦多久沒有滑鼠鍵盤輸入。
    pub idle_input_secs: f32,
    pub talk: Talk,
    /// 今天要上班（看辦公日曆）。
    pub workday: bool,
    /// 今天是哪個國定假日（辦公日曆的名稱，補假不算）。
    pub festival: Option<String>,
    /// 現在方便講話：沒有提醒卡、沒躲起來、沒在換桌寵。
    pub can_speak: bool,
    pub asleep: bool,
    /// 使用者幫牠取的名字（沒取是 `None`）。
    pub name: Option<String>,
    /// 牠怎麼叫使用者（沒設是 `None`）。
    pub user_name: Option<String>,
    /// 現在的天氣（天氣功能關著、或還沒抓到是 `None`）。
    pub weather: Option<petkit::weather::Hour>,
}

/// 打招呼、歡迎回來時叫使用者的名字：「小明，早安！」。
fn address(say: Say, ctx: &Ctx) -> Say {
    match ctx.user_name.as_deref() {
        Some(user) => Say {
            text: format!("{user}，{}", say.text),
            ..say
        },
        None => say,
    }
}

pub struct Chatter {
    rng: u64,
    started: f64,
    last_said: f64,
    last_react: f64,
    next_idle: Option<f64>,
    /// 講過的句子：同一組要大部分講過才重複（`say`）。不存檔：重開（通常是隔天開機）重新洗牌就好。
    heard: HashSet<String>,
    last_line: Option<String>,
    /// 這隻桌寵自己的閒聊（`pet.json` 的 `chat`）。
    pet_chat: Vec<String>,
    /// 夾在閒聊裡的功能小提示（`feature_tips`，設定一改就換）。
    tips: Vec<String>,
    greeted_on: Option<NaiveDate>,
    moments_day: Option<NaiveDate>,
    moments_done: Vec<Moment>,
    pokes: VecDeque<f64>,
    active_since: Option<f64>,
    last_rest: f64,
}

/// 重開柚伴之後還要記得的（存在核心的狀態檔）。時間存成牆上的時鐘，讀回來再換成這次執行的秒數。
/// 新增會跨時間的狀態（今天做過什麼、從什麼時候開始算）先想：重開之後該不該還在？該 → 放這裡。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ChatterSaved {
    /// 上次打招呼是哪一天：同一天重開不再打一次。
    pub greeted_on: Option<NaiveDate>,
    /// 今天講過哪幾個時間點（午餐、下班……）：在那段時間裡重開不再講一次。
    pub moments_day: Option<NaiveDate>,
    pub moments_done: Vec<Moment>,
    /// 從什麼時候開始連續用電腦、上次休息提醒什麼時候：重開接著算，休息提醒不會被重開延後。
    pub active_since: Option<NaiveDateTime>,
    pub last_rest: Option<NaiveDateTime>,
    /// 存的時候是幾點：關掉超過 `BREAK_SECS` 才打開，連續使用時間不接著算（等於休息過了）。
    pub saved_at: Option<NaiveDateTime>,
}

impl Chatter {
    /// `now` 是這次執行的秒數、`clock` 是同一刻的牆上時鐘（兩個一起才換算得回存起來的時間）。
    pub fn new(now: f64, seed: u64, saved: ChatterSaved, clock: NaiveDateTime) -> Self {
        let secs_ago = |t: NaiveDateTime| (clock - t).num_milliseconds() as f64 / 1000.0;
        let away_too_long = saved
            .saved_at
            .is_none_or(|t| secs_ago(t) > f64::from(BREAK_SECS));
        Self {
            rng: seed | 1,
            started: now,
            last_said: f64::NEG_INFINITY,
            last_react: f64::NEG_INFINITY,
            next_idle: None,
            heard: HashSet::new(),
            last_line: None,
            pet_chat: Vec::new(),
            tips: Vec::new(),
            greeted_on: saved.greeted_on,
            moments_day: saved.moments_day,
            moments_done: saved.moments_done,
            pokes: VecDeque::new(),
            active_since: saved
                .active_since
                .filter(|_| !away_too_long)
                .map(|t| now - secs_ago(t)),
            last_rest: saved
                .last_rest
                .map_or(f64::NEG_INFINITY, |t| now - secs_ago(t)),
        }
    }

    /// 要存的那份（`now`、`clock` 同 `new`）。
    pub fn saved(&self, now: f64, clock: NaiveDateTime) -> ChatterSaved {
        let at = |t: f64| {
            (t.is_finite()).then(|| clock - Duration::milliseconds(((now - t) * 1000.0) as i64))
        };
        ChatterSaved {
            greeted_on: self.greeted_on,
            moments_day: self.moments_day,
            moments_done: self.moments_done.clone(),
            active_since: self.active_since.and_then(at),
            last_rest: at(self.last_rest),
            saved_at: Some(clock),
        }
    }

    /// 桌寵身上發生了某件事，要不要回一句。
    pub fn on(&mut self, happening: Happening, ctx: &Ctx) -> Option<Say> {
        if ctx.talk == Talk::Never {
            return None;
        }
        let now = ctx.now;
        match happening {
            Happening::Clicked { during } => {
                if push_within(&mut self.pokes, now, POKE_WINDOW_SECS) >= POKES_TO_COMPLAIN {
                    self.pokes.clear();
                    return self.react(POKED, Some(Emote::Anger), ctx, true);
                }
                // 點牠是在問「等一下有什麼事」，沒事可報時也一定回，不然看起來像沒點到。
                self.react(clicked_lines(during, ctx.clock), None, ctx, true)
            }
            Happening::Petted => self.react(PETTED, None, ctx, false),
            Happening::Thrown { speed_dip } if speed_dip >= THROW_SPEED_DIP => {
                self.react(THROWN, None, ctx, false)
            }
            Happening::Thrown { .. } => None,
            Happening::Dizzy => self.react(DIZZY, None, ctx, true),
            Happening::Riding => self.react(RIDING, Some(Emote::Note), ctx, false),
            // 點心是使用者特地給的，一定道謝。
            Happening::Ate => self.react(ATE, None, ctx, true),
            Happening::Kicked { .. } => self.react(KICKED, None, ctx, false),
            // 跟道謝一樣是回應使用者給的東西，一定講（頭上的 ❓ 由 behavior 冒）。
            Happening::GaveUp { food: true } => self.react(GAVE_UP_FOOD, None, ctx, true),
            Happening::GaveUp { food: false } => self.react(GAVE_UP_BALL, None, ctx, true),
            Happening::Pounced => self.react(POUNCED, None, ctx, false),
            // 今天還沒打招呼的話，接下來的 `tick` 會打招呼，這裡不搶。
            Happening::Woke { slept_secs }
                if slept_secs >= WELCOME_BACK_SECS
                    && self.greeted_on == Some(day_of(ctx.clock)) =>
            {
                self.react(WELCOME_BACK, Some(Emote::Hearts), ctx, true)
                    .map(|s| address(s, ctx))
            }
            Happening::Woke { .. } => None,
        }
    }

    /// 每秒一次：打招呼、時間點、休息提醒、閒聊。
    pub fn tick(&mut self, ctx: &Ctx) -> Option<Say> {
        let now = ctx.now;
        let today = day_of(ctx.clock);
        if self.moments_day != Some(today) {
            self.moments_day = Some(today);
            self.moments_done.clear();
        }
        // 連續使用時間不管能不能講話都要記。
        if ctx.idle_input_secs >= BREAK_SECS {
            self.active_since = None;
        } else if self.active_since.is_none() {
            self.active_since = Some(now - ctx.idle_input_secs as f64);
        }

        if ctx.talk == Talk::Never
            || !ctx.can_speak
            || ctx.asleep
            || ctx.idle_input_secs >= PRESENT_SECS
            || now - self.started < GREET_DELAY_SECS
        {
            return None;
        }
        if self.greeted_on != Some(today) {
            self.greeted_on = Some(today);
            return Some(address(
                self.say(greeting_lines(ctx.clock, ctx.workday), None, now),
                ctx,
            ));
        }
        if now - self.last_said < MIN_GAP_SECS {
            return None;
        }
        // 半夜零點到清晨還算前一天（`day_of`），這時講會在同一個節日講兩次。
        if let Some(lines) = festival_lines(ctx.festival.as_deref(), ctx.clock.date())
            && i64::from(ctx.clock.hour()) >= DAY_STARTS_HOUR
            && !self.moments_done.contains(&Moment::Festival)
        {
            self.moments_done.push(Moment::Festival);
            return Some(self.say(lines, Some(Emote::Note), now));
        }
        if let Some(rule) = MOMENTS
            .iter()
            .find(|r| !self.moments_done.contains(&r.moment) && r.matches(ctx.clock, ctx.workday))
        {
            self.moments_done.push(rule.moment);
            return Some(self.say(rule.lines, None, now));
        }
        let range = if ctx.talk == Talk::Often {
            IDLE_CHAT_OFTEN_SECS
        } else {
            IDLE_CHAT_SOMETIMES_SECS
        };
        match self.next_idle {
            None => self.next_idle = Some(now + self.rand_range(range) as f64),
            Some(at) if now >= at => {
                self.next_idle = Some(now + self.rand_range(range) as f64);
                if let Some(user) = ctx.user_name.as_deref()
                    && self.rand01() < USER_CHAT_CHANCE
                {
                    let say = self.say(USER_IDLE_CHAT, None, now);
                    return Some(Say {
                        text: say.text.replace(USER_SLOT, user),
                        ..say
                    });
                }
                if let Some(name) = ctx.name.as_deref()
                    && self.rand01() < NAMED_CHAT_CHANCE
                {
                    let say = self.say(NAMED_IDLE_CHAT, None, now);
                    return Some(Say {
                        text: say.text.replace(NAME_SLOT, name),
                        ..say
                    });
                }
                let (pet_chat, tips) = (self.pet_chat.clone(), self.tips.clone());
                let mut pool = idle_lines(ctx.clock, ctx.workday, ctx.weather.as_ref());
                pool.extend(pet_chat.iter().chain(&tips).map(String::as_str));
                return Some(self.say(&pool, None, now));
            }
            Some(_) => {}
        }
        None
    }

    /// 回應使用者的動作；`always` = 一定回（抗議、頭暈），否則看機率。
    fn react(
        &mut self,
        lines: &[&str],
        emote: Option<Emote>,
        ctx: &Ctx,
        always: bool,
    ) -> Option<Say> {
        if !ctx.can_speak || (!always && ctx.now - self.last_react < REACT_GAP_SECS) {
            return None;
        }
        let chance = if ctx.talk == Talk::Often {
            REACT_CHANCE_OFTEN
        } else {
            REACT_CHANCE_SOMETIMES
        };
        if !always && self.rand01() >= chance {
            return None;
        }
        self.last_react = ctx.now;
        Some(Say {
            reply: true,
            ..self.say(lines, emote, ctx.now)
        })
    }

    /// 休息提醒（跟「講話」設定無關，每秒問一次）：連續用電腦滿 `every_secs` 而且離上次提醒也滿了，
    /// 回傳卡片上那句話。人離開五分鐘就重新算（`tick` 記的連續使用時間）。
    pub fn rest_due(&mut self, now: f64, every_secs: f64) -> Option<String> {
        let since = self.active_since?;
        if now - since < every_secs || now - self.last_rest < every_secs {
            return None;
        }
        self.last_rest = now;
        let minutes = ((now - since) / 60.0).round() as i64;
        Some(
            self.say(REST, None, now)
                .text
                .replace("{m}", &minutes.to_string()),
        )
    }

    /// 休息提醒還要幾秒才響、已經連續用了幾秒（跟 `rest_due` 同一套算法）；人離開過、還沒開始算是 `None`。
    pub fn rest_ahead(&self, now: f64, every_secs: f64) -> Option<(f64, f64)> {
        let since = self.active_since?;
        let due = (since + every_secs).max(self.last_rest + every_secs);
        Some(((due - now).max(0.0), now - since))
    }

    /// 要去換新版了（換的時候桌寵消失一陣子）：跟「講話」設定無關、專注中也講，不然看起來像當掉。
    pub fn update_leaving(&mut self, now: f64) -> Say {
        Say {
            reply: true,
            ..self.say(UPDATE_LEAVING, None, now)
        }
    }

    /// 換了一隻桌寵，新的那隻彈出來了：使用者選的，照「講話」設定以外一律講（跟被點一下一樣）。
    pub fn arrived(&mut self, ctx: &Ctx) -> Option<Say> {
        if ctx.talk == Talk::Never {
            return None;
        }
        match ctx.name.as_deref() {
            Some(name) => self.react(NAMED_ARRIVED, None, ctx, true).map(|say| Say {
                text: say.text.replace(NAME_SLOT, name),
                ..say
            }),
            None => self.react(ARRIVED, None, ctx, true),
        }
    }

    /// 牠自己拿出便當來吃。
    pub fn bento_start(&mut self, ctx: &Ctx) -> Option<Say> {
        self.remark(BENTO_START, ctx)
    }

    /// 變出分身了。
    pub fn clones_start(&mut self, ctx: &Ctx) -> Option<Say> {
        self.remark(CLONES_START, ctx)
    }

    /// 鑽進紙箱了。
    pub fn box_start(&mut self, ctx: &Ctx) -> Option<Say> {
        self.remark(BOX_START, ctx)
    }

    /// 幫我決定途中講的話：使用者叫牠做的事，照「講話」設定以外一律回（跟被點一下一樣）。
    pub fn decide(&mut self, line: &decide::Line, ctx: &Ctx) -> Option<Say> {
        let lines = match line {
            decide::Line::Start => DECIDE_START,
            decide::Line::StartBox => DECIDE_START_BOX,
            decide::Line::Sniff => DECIDE_SNIFF,
            decide::Line::Reroll(1) => DECIDE_REROLL_FIRST,
            decide::Line::Reroll(2) => DECIDE_REROLL_AGAIN,
            decide::Line::Reroll(_) => DECIDE_REROLL_MANY,
            decide::Line::Accept => DECIDE_ACCEPT,
            decide::Line::Cancel => DECIDE_CANCEL,
            decide::Line::Interrupted => DECIDE_INTERRUPTED,
        };
        self.react(lines, None, ctx, true)
    }

    /// 打開的紙條上寫什麼：(答案上面那句, 答案)。`yes` 是問「要不要」時抽到的答案，`question` 是問的那件事。
    pub fn decide_paper(
        &mut self,
        answer: &str,
        question: Option<&str>,
        yes: Option<bool>,
        now: f64,
    ) -> (String, String) {
        match (question, yes) {
            (Some(q), Some(yes)) => {
                let lines = if yes { DECIDE_YES } else { DECIDE_NO };
                (format!("{q}？"), self.say(lines, None, now).text)
            }
            _ => (self.say(DECIDE_CAPTION, None, now).text, answer.to_owned()),
        }
    }

    /// 自己的便當吃完了（不是使用者餵的，不道謝）。
    pub fn bento_eaten(&mut self, ctx: &Ctx) -> Option<Say> {
        if ctx.talk == Talk::Never {
            return None;
        }
        self.react(BENTO_EATEN, None, ctx, true)
    }

    /// 有小蟲飛來了。
    pub fn critter_seen(&mut self, kind: CritterKind, ctx: &Ctx) -> Option<Say> {
        let lines = match kind {
            CritterKind::Butterfly => BUTTERFLY_SEEN,
            CritterKind::Dragonfly => DRAGONFLY_SEEN,
            CritterKind::Bee => BEE_SEEN,
        };
        self.remark(lines, ctx)
    }

    /// 小蟲飛走了。
    pub fn critter_gone(&mut self, ctx: &Ctx) -> Option<Say> {
        self.remark(CRITTER_GONE, ctx)
    }

    /// 牠自己身邊發生的事順口講一句（不是回應使用者）：跟閒聊一樣，人不在、睡著、不方便講就不講。
    fn remark(&mut self, lines: &[&str], ctx: &Ctx) -> Option<Say> {
        if ctx.talk == Talk::Never
            || !ctx.can_speak
            || ctx.asleep
            || ctx.idle_input_secs >= PRESENT_SECS
        {
            return None;
        }
        Some(self.say(lines, None, ctx.now))
    }

    /// 休息提醒按了「稍後」：`minutes` 分鐘後再提醒一次。
    pub fn snooze_rest(&mut self, now: f64, minutes: u32, every_secs: f64) {
        self.last_rest = now - every_secs + f64::from(minutes) * 60.0;
    }

    /// 換桌寵時換上那隻自己的閒聊。
    pub fn set_pet_chat(&mut self, chat: Vec<String>) {
        self.pet_chat = chat;
    }

    /// 設定改了（開關功能、換快捷鍵、取名字）或換了桌寵時換上新的功能小提示。
    pub fn set_tips(&mut self, tips: Vec<String>) {
        self.tips = tips;
    }

    /// 從這一組裡挑還沒講過的；整組都講過了就重新洗牌（剛講完的那句除外，不會連著講兩次）。
    fn say(&mut self, lines: &[&str], emote: Option<Emote>, now: f64) -> Say {
        let unheard = |heard: &HashSet<String>| -> Vec<&str> {
            lines
                .iter()
                .copied()
                .filter(|l| !heard.contains(*l))
                .collect()
        };
        let mut pool = unheard(&self.heard);
        if pool.is_empty() {
            for l in lines {
                if self.last_line.as_deref() != Some(*l) {
                    self.heard.remove(*l);
                }
            }
            pool = unheard(&self.heard);
            if pool.is_empty() {
                pool = lines.to_vec();
            }
        }
        let line = pool[(self.rand01() * pool.len() as f32) as usize % pool.len()];
        self.heard.insert(line.to_owned());
        self.last_line = Some(line.to_owned());
        self.last_said = now;
        let chars = line.chars().count() as f32;
        Say {
            text: line.to_owned(),
            emote,
            secs: (SHOW_BASE_SECS + SHOW_PER_CHAR_SECS * chars).min(SHOW_MAX_SECS),
            reply: false,
        }
    }

    fn rand01(&mut self) -> f32 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        (self.rng >> 40) as f32 / (1u64 << 24) as f32
    }

    fn rand_range(&mut self, (lo, hi): (f32, f32)) -> f32 {
        lo + (hi - lo) * self.rand01()
    }
}

/// 記一次、丟掉時間窗外的，回傳窗內次數。
fn push_within(times: &mut VecDeque<f64>, now: f64, window: f64) -> usize {
    times.retain(|t| now - t <= window);
    times.push_back(now);
    times.len()
}

fn day_of(clock: NaiveDateTime) -> NaiveDate {
    (clock - Duration::hours(DAY_STARTS_HOUR)).date()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PartOfDay {
    Morning,
    Noon,
    Afternoon,
    Evening,
    Late,
}

fn part_of_day(clock: NaiveDateTime) -> PartOfDay {
    match clock.hour() {
        5..=10 => PartOfDay::Morning,
        11..=13 => PartOfDay::Noon,
        14..=17 => PartOfDay::Afternoon,
        18..=22 => PartOfDay::Evening,
        _ => PartOfDay::Late,
    }
}

fn greeting_lines(clock: NaiveDateTime, workday: bool) -> &'static [&'static str] {
    match part_of_day(clock) {
        PartOfDay::Morning if !workday => DAY_OFF,
        PartOfDay::Morning if clock.weekday() == Weekday::Mon => MONDAY_MORNING,
        PartOfDay::Morning => MORNING,
        PartOfDay::Noon => NOON,
        PartOfDay::Afternoon => AFTERNOON,
        PartOfDay::Evening => EVENING,
        PartOfDay::Late => LATE_NIGHT,
    }
}

/// 被點時講什麼：牠在睡、在吃優先，再看是早上還是深夜。
fn clicked_lines(during: ClickedDuring, clock: NaiveDateTime) -> &'static [&'static str] {
    match (during, part_of_day(clock)) {
        (ClickedDuring::Drowsy, _) => DROWSY_CLICKED,
        (ClickedDuring::Eating, _) => EATING_CLICKED,
        (ClickedDuring::Awake, PartOfDay::Morning) => MORNING_CLICKED,
        (ClickedDuring::Awake, PartOfDay::Late) => LATE_CLICKED,
        (ClickedDuring::Awake, _) => CLICKED,
    }
}

fn season_lines(clock: NaiveDateTime) -> &'static [&'static str] {
    match clock.month() {
        3..=5 => SPRING_CHAT,
        6..=9 => SUMMER_CHAT,
        10..=11 => AUTUMN_CHAT,
        _ => WINTER_CHAT,
    }
}

/// 照現在的天氣講的話（可能好幾組：又下雨又冷）。沒什麼特別的（多雲、二十幾度）就沒有。
fn weather_lines(now: &petkit::weather::Hour, clock: NaiveDateTime) -> Vec<&'static str> {
    use petkit::weather::{COLD_UNTIL, HOT_FROM, SUNNY_HOURS, Sky};
    let sky: &[&str] = match now.sky {
        Sky::Rain => RAIN_CHAT,
        Sky::Thunder => THUNDER_CHAT,
        Sky::Snow => SNOW_CHAT,
        Sky::Fog => FOG_CHAT,
        Sky::Clear if SUNNY_HOURS.contains(&clock.hour()) => SUNNY_CHAT,
        _ => &[],
    };
    let temp: &[&str] = if now.temp >= HOT_FROM {
        HOT_CHAT
    } else if now.temp <= COLD_UNTIL {
        COLD_CHAT
    } else {
        &[]
    };
    [sky, temp].concat()
}

/// 這個時候可以講的閒聊：共用的＋天氣（不知道天氣就講季節話、問天氣好不好）＋時段＋上班日或放假。
fn idle_lines(
    clock: NaiveDateTime,
    workday: bool,
    weather: Option<&petkit::weather::Hour>,
) -> Vec<&'static str> {
    let part = match part_of_day(clock) {
        PartOfDay::Morning | PartOfDay::Noon | PartOfDay::Afternoon => DAYTIME_CHAT,
        PartOfDay::Evening => EVENING_CHAT,
        PartOfDay::Late => LATE_CHAT,
    };
    let day = if workday { WORKDAY_CHAT } else { DAY_OFF_CHAT };
    let outside = match weather {
        Some(now) => weather_lines(now, clock),
        None => [season_lines(clock), ASK_WEATHER_CHAT].concat(),
    };
    [IDLE_CHAT, &outside, part, day].concat()
}

/// `official` = 辦公日曆上今天的國定假日名稱。
fn festival_lines(official: Option<&str>, date: NaiveDate) -> Option<&'static [&'static str]> {
    let official = official.and_then(|name| {
        FESTIVALS
            .iter()
            .find(|(key, _)| name.contains(key))
            .map(|(_, lines)| *lines)
    });
    let dated = || {
        DATED_FESTIVALS
            .iter()
            .find(|(m, d, _)| (date.month(), date.day()) == (*m, *d))
            .map(|(.., lines)| *lines)
    };
    let mothers_day = || {
        (NaiveDate::from_weekday_of_month_opt(date.year(), 5, Weekday::Sun, 2) == Some(date))
            .then_some(MOTHERS_DAY)
    };
    official.or_else(dated).or_else(mothers_day)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(y: i32, m: u32, d: u32, h: u32, min: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(y, m, d)
            .unwrap()
            .and_hms_opt(h, min, 0)
            .unwrap()
    }

    /// 這天已經打過招呼（測別的不會被招呼插隊）。
    fn greeted(y: i32, m: u32, d: u32) -> ChatterSaved {
        ChatterSaved {
            greeted_on: NaiveDate::from_ymd_opt(y, m, d),
            ..ChatterSaved::default()
        }
    }

    /// 2026-11-23 是星期一。
    fn ctx(now: f64, clock: NaiveDateTime) -> Ctx {
        Ctx {
            now,
            clock,
            idle_input_secs: 0.0,
            talk: Talk::Sometimes,
            workday: true,
            festival: None,
            can_speak: true,
            asleep: false,
            name: None,
            user_name: None,
            weather: None,
        }
    }

    #[test]
    fn idle_chat_follows_the_real_weather_instead_of_the_season() {
        use petkit::weather::{Hour, Sky};
        let clock = at(2026, 7, 15, 10, 0);
        let rainy_cold = Hour {
            at: clock,
            temp: 13.0,
            rain_chance: 80,
            sky: Sky::Rain,
        };
        let lines = idle_lines(clock, true, Some(&rainy_cold));
        assert!(RAIN_CHAT.iter().chain(COLD_CHAT).all(|s| lines.contains(s)));
        assert!(
            !lines
                .iter()
                .any(|s| SUMMER_CHAT.contains(s) && !COLD_CHAT.contains(s))
        );
        assert!(!lines.contains(&ASK_WEATHER_CHAT[0]));
        let unknown = idle_lines(clock, true, None);
        assert!(SUMMER_CHAT.iter().all(|s| unknown.contains(s)));
        assert!(unknown.contains(&ASK_WEATHER_CHAT[0]));
    }

    /// 從 `now` 開始每秒 tick 一次，跑 `secs` 秒（時鐘跟著走），收集講過的話。
    fn run(
        c: &mut Chatter,
        now: &mut f64,
        clock: &mut NaiveDateTime,
        secs: u32,
        edit: impl Fn(&mut Ctx),
    ) -> Vec<String> {
        let mut said = Vec::new();
        for _ in 0..secs {
            *now += 1.0;
            *clock += Duration::seconds(1);
            let mut x = ctx(*now, *clock);
            edit(&mut x);
            if let Some(s) = c.tick(&x) {
                said.push(s.text);
            }
        }
        said
    }

    #[test]
    fn greets_once_a_day_and_not_again_after_a_restart() {
        let (mut now, mut clock) = (0.0, at(2026, 11, 23, 9, 0));
        let mut c = Chatter::new(now, 7, ChatterSaved::default(), clock);
        let said = run(&mut c, &mut now, &mut clock, 10, |_| {});
        assert_eq!(said.len(), 1);
        assert!(
            MONDAY_MORNING.contains(&said[0].as_str()),
            "Monday morning greeting, got {said:?}"
        );

        let mut restarted = Chatter::new(0.0, 8, c.saved(now, clock), clock);
        now = 0.0;
        assert!(
            run(&mut restarted, &mut now, &mut clock, 10, |_| {}).is_empty(),
            "same day after restart: no second greeting"
        );

        let mut next_day = at(2026, 11, 24, 9, 0);
        let said = run(&mut restarted, &mut now, &mut next_day, 10, |_| {});
        assert!(
            said.iter().any(|s| MORNING.contains(&s.as_str())),
            "next morning greets again, got {said:?}"
        );
    }

    #[test]
    fn stays_quiet_when_nobody_is_there_or_talk_is_off() {
        let (mut now, mut clock) = (0.0, at(2026, 11, 23, 12, 0));
        let mut c = Chatter::new(now, 7, ChatterSaved::default(), clock);
        assert!(
            run(&mut c, &mut now, &mut clock, 120, |x| x.idle_input_secs =
                600.0)
            .is_empty(),
            "away from the computer"
        );
        assert!(
            run(&mut c, &mut now, &mut clock, 120, |x| x.talk = Talk::Never).is_empty(),
            "talk off"
        );
        assert!(
            run(&mut c, &mut now, &mut clock, 120, |x| x.can_speak = false).is_empty(),
            "a reminder card is up"
        );
        assert_eq!(
            run(&mut c, &mut now, &mut clock, 120, |_| {}).len(),
            2,
            "back: greeting, then lunch after the gap"
        );
    }

    #[test]
    fn says_each_moment_once_inside_its_window() {
        let (mut now, mut clock) = (0.0, at(2026, 11, 23, 11, 40));
        let mut c = Chatter::new(now, 7, greeted(2026, 11, 23), clock);
        let said = run(&mut c, &mut now, &mut clock, 60 * 60, |_| {});
        let lunch = MOMENTS
            .iter()
            .find(|r| r.moment == Moment::Lunch)
            .unwrap()
            .lines;
        assert_eq!(
            said.iter().filter(|s| lunch.contains(&s.as_str())).count(),
            1,
            "lunch exactly once, got {said:?}"
        );
    }

    #[test]
    fn a_restart_inside_a_moment_window_does_not_say_it_again() {
        let (mut now, mut clock) = (0.0, at(2026, 11, 23, 11, 50));
        let mut c = Chatter::new(now, 7, greeted(2026, 11, 23), clock);
        let lunch = MOMENTS
            .iter()
            .find(|r| r.moment == Moment::Lunch)
            .unwrap()
            .lines;
        assert!(
            run(&mut c, &mut now, &mut clock, 60, |_| {})
                .iter()
                .any(|s| lunch.contains(&s.as_str()))
        );
        // 12:00 關掉再開（自動更新也會這樣）：午餐那句不再講。
        let mut c = Chatter::new(0.0, 8, c.saved(now, clock), clock);
        now = 0.0;
        let said = run(&mut c, &mut now, &mut clock, 20 * 60, |_| {});
        assert!(
            !said.iter().any(|s| lunch.contains(&s.as_str())),
            "{said:?}"
        );
    }

    #[test]
    fn continuous_use_survives_a_quick_restart_but_not_a_long_one() {
        const EVERY: f64 = 30.0 * 60.0;
        let (mut now, mut clock) = (0.0, at(2026, 11, 23, 13, 0));
        let mut c = Chatter::new(now, 7, greeted(2026, 11, 23), clock);
        let quiet = |x: &mut Ctx| x.talk = Talk::Never;
        run(&mut c, &mut now, &mut clock, 20 * 60, quiet);
        let saved = c.saved(now, clock);
        // 一分鐘後重開：已經用了 21 分鐘，再 9 分鐘就提醒（不是從 0 重算）。
        clock += Duration::minutes(1);
        let mut quick = Chatter::new(0.0, 8, saved.clone(), clock);
        let mut t = 0.0;
        let mut due = Vec::new();
        for _ in 0..10 * 60 {
            t += 1.0;
            clock += Duration::seconds(1);
            let mut x = ctx(t, clock);
            quiet(&mut x);
            quick.tick(&x);
            due.extend(quick.rest_due(t, EVERY));
        }
        assert_eq!(
            due.len(),
            1,
            "rest reminder about 9 minutes after the restart"
        );
        // 關了十分鐘才打開：當作休息過了，重新算。
        let mut long = Chatter::new(0.0, 8, saved, clock + Duration::minutes(10));
        assert!(long.rest_due(25.0 * 60.0, EVERY).is_none() && long.active_since.is_none());
    }

    #[test]
    fn off_work_only_on_workdays() {
        let off = MOMENTS
            .iter()
            .find(|r| r.moment == Moment::OffWork)
            .unwrap();
        assert!(off.matches(at(2026, 11, 23, 18, 0), true));
        assert!(
            !off.matches(at(2026, 11, 23, 18, 0), false),
            "national holiday on a weekday"
        );
        let late = MOMENTS.iter().find(|r| r.moment == Moment::Late).unwrap();
        assert!(
            late.matches(at(2026, 11, 23, 1, 0), true),
            "late-night window crosses midnight"
        );
    }

    #[test]
    fn rest_reminder_after_long_use_even_when_not_talking_and_a_break_resets_it() {
        const EVERY: f64 = 30.0 * 60.0;
        let now = std::cell::Cell::new(0.0);
        let mut clock = at(2026, 11, 23, 13, 0);
        let mut c = Chatter::new(now.get(), 7, greeted(2026, 11, 23), clock);
        // 一秒一秒跑：`tick` 記連續使用時間，`rest_due` 問要不要提醒。
        let mut run_rest = |c: &mut Chatter, secs: u32, idle: f32| -> Vec<String> {
            let mut out = Vec::new();
            for _ in 0..secs {
                now.set(now.get() + 1.0);
                clock += Duration::seconds(1);
                let mut x = ctx(now.get(), clock);
                x.talk = Talk::Never;
                x.idle_input_secs = idle;
                c.tick(&x);
                out.extend(c.rest_due(now.get(), EVERY));
            }
            out
        };
        assert!(run_rest(&mut c, 29 * 60, 0.0).is_empty());
        let due = run_rest(&mut c, 2 * 60, 0.0);
        assert_eq!(
            due.len(),
            1,
            "rest reminder at 30 minutes even with talking off, got {due:?}"
        );
        assert!(due[0].contains("30") || due[0].contains("遠方"), "{due:?}");

        run_rest(&mut c, 6 * 60, 360.0);
        assert!(
            run_rest(&mut c, 25 * 60, 0.0).is_empty(),
            "a 6-minute break restarts the count"
        );

        // 稍後 5 分鐘：5 分鐘後再一次。
        let due = run_rest(&mut c, 6 * 60, 0.0);
        assert_eq!(due.len(), 1);
        c.snooze_rest(now.get(), 5, EVERY);
        assert!(run_rest(&mut c, 4 * 60, 0.0).is_empty());
        assert_eq!(
            run_rest(&mut c, 2 * 60, 0.0).len(),
            1,
            "snoozed rest reminder comes back after 5 minutes"
        );
    }

    #[test]
    fn feature_tips_follow_the_settings_and_show_up_in_idle_chat() {
        use petkit::config::Config;
        use petkit::hotkey::Hotkey;
        let mut config = Config::default();
        config.features.snip = false;
        let tips = feature_tips(&config, "capybara");
        assert!(tips.iter().any(|t| t.contains("餵我吃")), "{tips:?}");
        assert!(
            !tips.iter().any(|t| t.contains("截圖")),
            "a feature the user turned off is never mentioned: {tips:?}"
        );
        assert!(tips.iter().any(|t| t.contains("取一個")), "{tips:?}");

        config.features.snip = true;
        config.snip_key = Some(Hotkey::plain(0x73));
        config.pet_names.insert("capybara".into(), "柚柚".into());
        let tips = feature_tips(&config, "capybara");
        assert!(
            tips.iter().any(|t| t.starts_with("按 F4 可以截圖")),
            "names the key the user set: {tips:?}"
        );
        assert!(!tips.iter().any(|t| t.contains("取一個")), "named already");

        // 閒聊會講到：一直講下去，提示一定會輪到。
        let (mut now, mut clock) = (0.0, at(2026, 11, 23, 10, 0));
        let mut c = Chatter::new(now, 7, greeted(2026, 11, 23), clock);
        c.set_tips(tips.clone());
        let said = run(&mut c, &mut now, &mut clock, 24 * 3600, |_| {});
        assert!(
            said.iter().any(|s| tips.contains(s)),
            "a tip comes up in idle chat"
        );
    }

    #[test]
    fn complains_when_poked() {
        let clock = at(2026, 11, 23, 10, 0);
        let mut c = Chatter::new(0.0, 7, greeted(2026, 11, 23), clock);
        let mut said = Vec::new();
        for i in 0..5 {
            said.extend(c.on(
                Happening::Clicked {
                    during: ClickedDuring::Awake,
                },
                &ctx(100.0 + i as f64, clock),
            ));
        }
        assert!(
            said.last()
                .is_some_and(|s| POKED.contains(&s.text.as_str())),
            "fifth poke complains, got {said:?}"
        );
        assert!(
            said.iter().all(|s| s.reply),
            "reacting to a poke is a reply: it still speaks while focusing"
        );
        assert_eq!(
            c.on(Happening::Thrown { speed_dip: 300.0 }, &ctx(300.0, clock)),
            None,
            "a gentle drop is not a throw"
        );
    }

    #[test]
    fn greets_and_welcomes_back_by_the_users_name() {
        let (mut now, mut clock) = (0.0, at(2026, 11, 23, 9, 0));
        let mut c = Chatter::new(now, 7, ChatterSaved::default(), clock);
        let said = run(&mut c, &mut now, &mut clock, 10, |x| {
            x.user_name = Some("小明".into())
        });
        assert!(said.len() == 1 && said[0].starts_with("小明，"), "{said:?}");
        let mut x = ctx(now + 100.0, clock);
        x.user_name = Some("小明".into());
        let back = c
            .on(
                Happening::Woke {
                    slept_secs: WELCOME_BACK_SECS,
                },
                &x,
            )
            .unwrap();
        assert!(
            back.text.starts_with("小明，") && WELCOME_BACK.iter().any(|l| back.text.ends_with(l)),
            "{back:?}"
        );
    }

    #[test]
    fn a_newly_switched_pet_says_hello_by_its_name() {
        let clock = at(2026, 11, 23, 10, 0);
        let mut c = Chatter::new(0.0, 7, greeted(2026, 11, 23), clock);
        let hello = c.arrived(&ctx(100.0, clock)).unwrap();
        assert!(
            ARRIVED.contains(&hello.text.as_str()) && hello.reply,
            "{hello:?}"
        );
        let mut x = ctx(101.0, clock);
        x.name = Some("圓圓".into());
        let named = c.arrived(&x).unwrap();
        assert!(
            named.text.contains("圓圓") && !named.text.contains(NAME_SLOT),
            "{named:?}"
        );
        x.talk = Talk::Never;
        assert_eq!(c.arrived(&x), None, "talking turned off");
    }

    #[test]
    fn calls_itself_by_its_name_now_and_then_only_once_named() {
        // 晚上七點到十點半：沒有時間點的話，只剩閒聊。
        let chat = |name: Option<&str>| {
            let (mut now, mut clock) = (0.0, at(2026, 11, 23, 19, 0));
            let mut c = Chatter::new(now, 7, greeted(2026, 11, 23), clock);
            run(&mut c, &mut now, &mut clock, 3 * 3600 + 30 * 60, |x| {
                x.talk = Talk::Often;
                x.name = name.map(str::to_owned);
            })
        };
        let named = chat(Some("圓圓"));
        let with_name = named.iter().filter(|s| s.contains("圓圓")).count();
        assert!(
            with_name > 0 && with_name < named.len(),
            "sometimes, not always: {named:?}"
        );
        assert!(named.iter().all(|s| !s.contains(NAME_SLOT)), "{named:?}");
        let unnamed = chat(None);
        assert!(
            unnamed
                .iter()
                .all(|s| idle_lines(at(2026, 11, 23, 20, 0), true, None).contains(&s.as_str())),
            "{unnamed:?}"
        );
        assert_eq!(
            milestone_line(100, Some("圓圓")),
            "圓圓陪你 100 天了！謝謝你一直陪著我～"
        );
        assert_eq!(
            milestone_line(100, None),
            "我們一起過了 100 天了！謝謝你一直陪著我"
        );
    }

    #[test]
    fn says_the_festival_once_and_not_again_after_a_restart() {
        // 2026-09-25 中秋節（星期五、放假）。
        let festival = |x: &mut Ctx| {
            x.workday = false;
            x.festival = Some("中秋節".into());
        };
        let mid_autumn = FESTIVALS.iter().find(|(k, _)| *k == "中秋節").unwrap().1;
        let (mut now, mut clock) = (0.0, at(2026, 9, 25, 9, 0));
        let mut c = Chatter::new(now, 7, greeted(2026, 9, 25), clock);
        let said = run(&mut c, &mut now, &mut clock, 120, festival);
        assert_eq!(
            said.iter()
                .filter(|s| mid_autumn.contains(&s.as_str()))
                .count(),
            1,
            "{said:?}"
        );

        let mut restarted = Chatter::new(0.0, 8, c.saved(now, clock), clock);
        now = 0.0;
        let said = run(&mut restarted, &mut now, &mut clock, 120, festival);
        assert!(
            said.iter().all(|s| !mid_autumn.contains(&s.as_str())),
            "same day after restart: {said:?}"
        );
    }

    #[test]
    fn clicks_get_different_lines_while_drowsy_eating_or_late_at_night() {
        let clicked = |during, clock| {
            let mut c = Chatter::new(0.0, 7, ChatterSaved::default(), clock);
            c.on(Happening::Clicked { during }, &ctx(100.0, clock))
                .expect("a click always gets an answer")
                .text
        };
        let afternoon = at(2026, 11, 23, 15, 0);
        let midnight = at(2026, 11, 23, 23, 30);
        let pairs = [
            (clicked(ClickedDuring::Awake, afternoon), CLICKED),
            (clicked(ClickedDuring::Awake, midnight), LATE_CLICKED),
            (clicked(ClickedDuring::Drowsy, midnight), DROWSY_CLICKED),
            (clicked(ClickedDuring::Eating, afternoon), EATING_CLICKED),
        ];
        for (said, pool) in pairs {
            assert!(pool.contains(&said.as_str()), "{said}");
        }
    }

    #[test]
    fn festivals_off_the_office_calendar_go_by_date() {
        let d = |y, m, day| NaiveDate::from_ymd_opt(y, m, day).unwrap();
        let christmas = DATED_FESTIVALS
            .iter()
            .find(|(m, day, _)| (*m, *day) == (12, 25))
            .unwrap()
            .2;
        assert_eq!(
            festival_lines(Some("行憲紀念日"), d(2026, 12, 25)),
            Some(christmas),
            "a holiday without its own lines still gets Christmas"
        );
        assert_eq!(
            festival_lines(None, d(2027, 5, 9)),
            Some(MOTHERS_DAY),
            "second Sunday of May"
        );
        assert_eq!(festival_lines(None, d(2027, 5, 2)), None);
    }

    #[test]
    fn idle_chat_mixes_in_lines_for_the_season() {
        let chat = |clock| {
            let mut now = 0.0;
            let mut clock = clock;
            let mut c = Chatter::new(now, 7, ChatterSaved::default(), clock);
            run(&mut c, &mut now, &mut clock, 6 * 3600, |x| {
                x.talk = Talk::Often;
                x.workday = false;
            })
        };
        let winter = chat(at(2026, 1, 10, 19, 0));
        assert!(
            winter.iter().any(|s| WINTER_CHAT.contains(&s.as_str())),
            "{winter:?}"
        );
        assert!(
            winter.iter().all(|s| !SUMMER_CHAT.contains(&s.as_str())),
            "{winter:?}"
        );
    }

    #[test]
    fn says_every_line_of_a_set_before_repeating_any() {
        let mut c = Chatter::new(0.0, 7, ChatterSaved::default(), at(2026, 11, 23, 10, 0));
        let mut say = |i: usize| c.say(IDLE_CHAT, None, i as f64).text;
        let first: Vec<String> = (0..IDLE_CHAT.len()).map(&mut say).collect();
        let mut unique = first.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(unique.len(), IDLE_CHAT.len(), "{first:?}");
        assert_ne!(
            say(IDLE_CHAT.len()),
            *first.last().unwrap(),
            "reshuffling never repeats the line just said"
        );
    }

    #[test]
    fn idle_chat_fits_the_time_of_day_and_whether_it_is_a_day_off() {
        // 2026-11-28 星期六，晚上十一點到凌晨兩點。
        let (mut now, mut clock) = (0.0, at(2026, 11, 28, 23, 0));
        let mut c = Chatter::new(now, 7, greeted(2026, 11, 28), clock);
        let said = run(&mut c, &mut now, &mut clock, 3 * 3600, |x| {
            x.talk = Talk::Often;
            x.workday = false;
        });
        let any_of = |pool: &[&str]| said.iter().any(|s| pool.contains(&s.as_str()));
        assert!(any_of(LATE_CHAT) && any_of(DAY_OFF_CHAT), "{said:?}");
        assert!(!any_of(DAYTIME_CHAT) && !any_of(WORKDAY_CHAT), "{said:?}");
    }

    #[test]
    fn idle_chat_mixes_in_the_pets_own_lines_and_the_users_name() {
        let (mut now, mut clock) = (0.0, at(2026, 11, 23, 19, 0));
        let mut c = Chatter::new(now, 7, greeted(2026, 11, 23), clock);
        // 跟 `pets/` 裡的一樣十句。
        let pet_chat: Vec<String> = (1..=10).map(|i| format!("喵～{i}")).collect();
        c.set_pet_chat(pet_chat.clone());
        let said = run(&mut c, &mut now, &mut clock, 3 * 3600 + 30 * 60, |x| {
            x.talk = Talk::Often;
            x.user_name = Some("小明".into());
        });
        assert!(said.iter().any(|s| pet_chat.contains(s)), "{said:?}");
        assert!(
            said.iter()
                .any(|s| s.contains("小明") && !s.contains(USER_SLOT)),
            "{said:?}"
        );
    }
}
