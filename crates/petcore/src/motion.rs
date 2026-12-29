//! 引擎墊底效果的幅度與時間：動作怎麼算在 `behavior.rs` 的 `Pet::pose`、Zzz 在 `effects.rs`，數字都放這裡。
//! `docs/pet-pack-spec.md` 1.3 的表由這裡的數字產生，改了數字要更新它（怎麼更新見最下面的測試）；
//! 改的是算法（例如點一下變點兩下）的話，`spec_section` 裡的說明文字也要一起改。
//!
//! 縮放是（寬, 高）的倍率；高度、距離以站姿身高計；角度的單位是度。

/// 呼吸：高度在 `rest` 上下 `height`，寬度反向 `width`。
pub struct Breath {
    pub rest: f32,
    pub height: f32,
    pub width: f32,
    pub secs: f32,
}

pub const IDLE_BREATH: Breath = Breath {
    rest: 1.0,
    height: 0.015,
    width: 0.008,
    secs: 3.0,
};
/// 坐著呼吸比站著慢。
pub const SIT_BREATH: Breath = Breath {
    rest: 1.0,
    height: 0.012,
    width: 0.006,
    secs: 4.0,
};
pub const SLEEP_BREATH: Breath = Breath {
    rest: 0.97,
    height: 0.02,
    width: 0.01,
    secs: 4.5,
};

/// 走一步：離地多高、左右搖幾度。
pub struct Step {
    pub lift: f32,
    pub sway_deg: f32,
}

/// 每秒踏幾步（小跑步時跟著速度加快）。
pub const STEPS_PER_SEC: f32 = 2.2;
pub const WALK_STEP: Step = Step {
    lift: 0.05,
    sway_deg: 3.5,
};
pub const RUN_STEP: Step = Step {
    lift: 0.08,
    sway_deg: 3.5,
};
pub const CHASE_STEP: Step = Step {
    lift: 0.08,
    sway_deg: 4.0,
};
pub const FETCH_STEP: Step = Step {
    lift: 0.07,
    sway_deg: 3.5,
};
/// 爬牆：每一步離牆多遠。
pub const CLIMB_STEP_AWAY: f32 = 0.03;

/// 走路速度的倍率：散步（隨機範圍）、小跑步、追東西、去拿點心和球、爬牆（動畫預覽看過：太慢會很拖沓）。
pub const WALK_SPEED_MUL: (f32, f32) = (0.7, 1.3);
pub const RUN_SPEED_MUL: f32 = 1.9;
pub const CHASE_SPEED_MUL: f32 = 2.4;
pub const FETCH_SPEED_MUL: f32 = 2.0;
pub const CLIMB_SPEED_MUL: f32 = 1.6;

/// 跳躍：全長、離地多高、蹲下和落地時壓扁多少。
pub struct Jump {
    pub secs: f32,
    pub height: f32,
    pub squash: f32,
}

pub const HOP: Jump = Jump {
    secs: 0.55,
    height: 0.14,
    squash: 0.09,
};
pub const POUNCE: Jump = Jump {
    secs: 0.7,
    height: 0.55,
    squash: 0.14,
};
pub const HAPPY: Jump = Jump {
    secs: 0.8,
    height: 0.35,
    squash: 0.12,
};
/// 提醒：一輪分成幾拍，前幾拍各跳一下，剩下的停著。
pub const NOTIFY_CYCLE_SECS: f32 = 1.6;
pub const NOTIFY_BEATS: f32 = 4.0;
pub const NOTIFY_JUMPS: f32 = 2.0;
pub const NOTIFY: Jump = Jump {
    secs: NOTIFY_CYCLE_SECS / NOTIFY_BEATS,
    height: 0.08,
    squash: 0.06,
};
/// 跳躍的三段比例：先蹲（預備動作）、空中、落地壓扁。
pub const JUMP_CROUCH: f32 = 0.2;
pub const JUMP_LAND: f32 = 0.18;
/// 離地、著地的瞬間拉長「壓扁」的幾倍。
pub const JUMP_STRETCH: f32 = 0.6;
/// 高度變化多少，寬度就反向變化它的幾倍（跳躍、落地、起跳前的蹲）。
pub const WIDTH_PER_SQUASH: f32 = 0.7;

/// 拖曳：鐘擺最多擺幾度。
pub const DRAG_MAX_ANGLE: f32 = 28.0;
pub const DRAG_SCALE: (f32, f32) = (0.97, 1.05);
/// 掉落：往旁邊飛時最多斜幾度。
pub const MAX_TUMBLE_DEG: f32 = 22.0;
pub const FALL_SCALE: (f32, f32) = (0.94, 1.08);
/// 落地：先壓扁、再微微彈高、最後停穩（阻尼彈簧），所以比單純壓扁長一點。
pub const LAND_SECS: f32 = 0.45;
pub const LAND_SQUASH: f32 = 0.2;
pub const LAND_DECAY: f32 = 9.0;
pub const LAND_SPRING_HZ: f32 = 2.6;
/// 起跳前蹲多久（預備動作）。
pub const LEAP_CROUCH_SECS: f32 = 0.18;
pub const LEAP_CROUCH_SQUASH: f32 = 0.12;
/// 從牆上跳下前，最後這段時間身體往牆壓低（預備動作）。
pub const LEAP_WINDUP_SECS: f32 = 0.25;
pub const LEAP_WINDUP_SQUASH: f32 = 0.14;

/// 滑鼠在附近時往那邊歪幾度；張望時也往前傾這麼多。
pub const LEAN_DEG: f32 = 3.0;
pub const LOOK_SECS: f32 = 1.8;
/// 張望：這一段（占全長的比例）轉去看另一邊。
pub const LOOK_AWAY: (f32, f32) = (0.35, 0.75);

/// 待機時每隔這麼久眨一次眼，每次閉眼這麼久。
pub const BLINK_EVERY_SECS: f32 = 3.7;
pub const BLINK_SECS: f32 = 0.14;

/// 講話時身體一上一下的頻率（次／秒）、高度的幅度、寬度反向變化它的幾倍。
pub const TALK_BOB_HZ: f32 = 2.4;
pub const TALK_BOB: f32 = 0.025;
pub const TALK_WIDTH_PER_BOB: f32 = 0.5;

/// 打瞌睡：前半段點一下頭，後半段不動。
pub const DOZE_SECS: f32 = 2.6;
pub const DOZE_NOD_DEG: f32 = 7.0;
pub const DOZE_SQUASH: f32 = 0.03;

/// 打哈欠：中間身體往上伸多少（寬, 高）。
pub const YAWN_SECS: f32 = 1.6;
pub const YAWN_STRETCH: (f32, f32) = (0.025, 0.05);

/// 伸懶腰：先往下蹲（占全長的比例、蹲下是伸長的幾倍），再往上伸長（寬, 高）。
pub const STRETCH_SECS: f32 = 1.1;
pub const STRETCH_CROUCH: f32 = 0.25;
pub const STRETCH_CROUCH_DEPTH: f32 = 0.4;
pub const STRETCH: (f32, f32) = (0.05, 0.09);

/// 被摸頭：漸漸變小的搖晃。
pub const PETTED_SECS: f32 = 1.4;
pub const PETTED_SWAY_HZ: f32 = 3.0;
pub const PETTED_SWAY_DEG: f32 = 6.0;
pub const PETTED_STRETCH: f32 = 0.04;
pub const PETTED_LIFT: f32 = 0.03;

/// 頭暈多久、搖晃的角度與頻率、過了幾成開始站穩。
pub const DIZZY_SECS: f32 = 3.4;
pub const DIZZY_SWAY_DEG: f32 = 11.0;
pub const DIZZY_SWAY_HZ: f32 = 0.9;
pub const DIZZY_SQUASH: f32 = 0.03;
pub const DIZZY_LIFT: f32 = 0.02;
pub const DIZZY_SETTLE_FROM: f32 = 0.75;

/// 吃點心：吃多久、每秒幾口、每一口壓多少（寬, 高）。
pub const EAT_SECS: f32 = 2.2;
pub const EAT_BITES_PER_SEC: f32 = 3.0;
pub const EAT_SQUASH: (f32, f32) = (0.03, 0.05);

/// 轉身：先壓窄、到一半換面、再撐回來，不要瞬間翻面。
pub const TURN_SECS: f32 = 0.16;
pub const TURN_MIN_WIDTH: f32 = 0.15;

/// 睡覺的 Z：同時幾個、多久飄完一輪。
pub const ZZZ_COUNT: usize = 3;
pub const ZZZ_CYCLE_SECS: f32 = 2.4;
/// 從哪裡冒出來：重心往前（睡姿圖寬的幾倍）、離地（睡姿圖高的幾倍）。
pub const ZZZ_FROM: (f32, f32) = (0.3, 0.85);
/// 飄多遠：往前、往上。
pub const ZZZ_DRIFT: (f32, f32) = (0.25, 0.35);
/// 一開始多大、飄完時多大了多少。
pub const ZZZ_SIZE: f32 = 0.1;
pub const ZZZ_GROW: f32 = 0.08;
/// 從往後這麼多度，轉到往前這麼多度。
pub const ZZZ_TURN_DEG: f32 = 10.0;

#[cfg(test)]
mod tests {
    use super::*;

    const BEGIN: &str =
        "<!-- 引擎數值：開始（由 crates/petcore/src/motion.rs 產生，不要手改） -->\n";
    const END: &str = "<!-- 引擎數值：結束 -->\n";
    /// 設了這個環境變數，測試就把規範裡的那一段換成最新的，而不是比對。
    const UPDATE_VAR: &str = "YOUBAN_DESKTOP_PET_UPDATE_SPEC";

    /// 最多三位小數，去掉尾巴的 0。
    fn n(v: f32) -> String {
        let v = (v as f64 * 1000.0).round() / 1000.0;
        format!("{v}")
    }

    fn pct(v: f32) -> String {
        format!("{}%", n(v * 100.0))
    }

    /// 帶正負號的變化量：`+5%`、`−3%`。
    fn change(v: f32) -> String {
        format!("{}{}", if v < 0.0 { "−" } else { "+" }, pct(v.abs()))
    }

    fn breath(b: &Breath) -> (String, String) {
        let height = if b.rest == 1.0 {
            format!("高 ±{}", pct(b.height))
        } else {
            format!("高 {}～{}", pct(b.rest - b.height), pct(b.rest + b.height))
        };
        (
            format!("{height}、寬反向 ±{}", pct(b.width)),
            format!("{} 秒一輪", n(b.secs)),
        )
    }

    fn scale((width, height): (f32, f32)) -> String {
        format!("高 {}、寬 {}", change(height - 1.0), change(width - 1.0))
    }

    /// 落地彈簧：多久第一次回到原狀、之後最多彈過頭多少。
    fn land_rebound() -> (f32, f32) {
        let back = 0.25 / LAND_SPRING_HZ;
        let over = (0..=1000)
            .map(|i| LAND_SECS * i as f32 / 1000.0)
            .map(|t| {
                let wave = (std::f32::consts::TAU * LAND_SPRING_HZ * t).cos();
                -LAND_SQUASH * (-LAND_DECAY * t).exp() * wave
            })
            .fold(0.0, f32::max);
        (back, over)
    }

    fn spec_section() -> String {
        let mut out = String::from("| 狀態 | 伸縮 | 位移與旋轉 | 時間 |\n|---|---|---|---|\n");
        let mut row = |state: &str, stretch: &str, moves: &str, time: &str| {
            out += &format!("| {state} | {stretch} | {moves} | {time} |\n");
        };
        let lean = format!("滑鼠在附近時往那邊歪，最多 {} 度", n(LEAN_DEG));

        let (stretch, time) = breath(&IDLE_BREATH);
        row("`idle`", &stretch, &lean, &time);
        row(
            "`blink`",
            "同 `idle`",
            "同 `idle`",
            &format!(
                "站著時每 {} 秒眨一次，每次 {} 秒",
                n(BLINK_EVERY_SECS),
                n(BLINK_SECS)
            ),
        );
        let (stretch, time) = breath(&SIT_BREATH);
        row("`sit`", &stretch, "—", &time);
        let (stretch, time) = breath(&SLEEP_BREATH);
        row("`sleep`", &stretch, "飄 Zzz（見下面）", &time);

        row(
            "`walk`",
            "—",
            &format!(
                "每步離地身高的 {}，左右搖 ±{} 度",
                pct(WALK_STEP.lift),
                n(WALK_STEP.sway_deg)
            ),
            &format!("每秒 {} 步，走得比平常快時照倍率變快", n(STEPS_PER_SEC)),
        );
        for (state, step, mul) in [
            ("`walk`（小跑步）", RUN_STEP, RUN_SPEED_MUL),
            ("`walk`（追東西）", CHASE_STEP, CHASE_SPEED_MUL),
            ("`walk`（去拿點心、球）", FETCH_STEP, FETCH_SPEED_MUL),
        ] {
            row(
                state,
                "—",
                &format!("離地 {}，左右搖 ±{} 度", pct(step.lift), n(step.sway_deg)),
                &format!("每秒約 {:.1} 步", STEPS_PER_SEC * mul),
            );
        }
        row(
            "`drag`",
            &scale(DRAG_SCALE),
            &format!(
                "以圖的頂端中間為軸，照拖的速度甩，約 ±{} 度",
                n(DRAG_MAX_ANGLE)
            ),
            "跟著滑鼠",
        );
        row(
            "`fall`",
            &scale(FALL_SCALE),
            &format!("往旁邊飛時斜，最多 {} 度", n(MAX_TUMBLE_DEG)),
            "到落地為止",
        );
        let (back, over) = land_rebound();
        row(
            "`land`",
            &format!(
                "一落地高 {}、寬 {}，約 {back:.1} 秒回到原狀，再彈過頭約 {:.1}% 後停穩",
                change(-LAND_SQUASH),
                change(LAND_SQUASH * WIDTH_PER_SQUASH),
                over * 100.0
            ),
            "—",
            &format!("{} 秒", n(LAND_SECS)),
        );
        row(
            "`land`（跳出去前的蹲）",
            &format!(
                "高漸漸到 {}、寬 {}",
                change(-LEAP_CROUCH_SQUASH),
                change(LEAP_CROUCH_SQUASH * WIDTH_PER_SQUASH)
            ),
            "—",
            &format!("{} 秒", n(LEAP_CROUCH_SECS)),
        );
        for (state, jump, time) in [
            (
                "`notify`",
                NOTIFY,
                format!(
                    "{} 秒一輪：連跳 {} 下（各 {} 秒），停 {} 秒",
                    n(NOTIFY_CYCLE_SECS),
                    n(NOTIFY_JUMPS),
                    n(NOTIFY.secs),
                    n(NOTIFY.secs * (NOTIFY_BEATS - NOTIFY_JUMPS))
                ),
            ),
            ("`happy`（被點）", HAPPY, format!("{} 秒", n(HAPPY.secs))),
            ("`hop`", HOP, format!("{} 秒", n(HOP.secs))),
            ("`hop`（撲東西）", POUNCE, format!("{} 秒", n(POUNCE.secs))),
        ] {
            row(
                state,
                &format!("跳躍（見下面），壓扁 {}", pct(jump.squash)),
                &format!("離地身高的 {}", pct(jump.height)),
                &time,
            );
        }
        row(
            "`happy`（被摸）",
            &format!("高最多 {}", change(PETTED_STRETCH)),
            &format!(
                "左右搖 ±{} 度、離地最多 {}，都漸漸變小到 0",
                n(PETTED_SWAY_DEG),
                pct(PETTED_LIFT)
            ),
            &format!("{} 秒，每秒搖 {} 個來回", n(PETTED_SECS), n(PETTED_SWAY_HZ)),
        );
        row(
            "`talk`",
            &format!(
                "高 0～{}、寬 0～{}",
                change(TALK_BOB),
                change(-TALK_BOB * TALK_WIDTH_PER_BOB)
            ),
            &format!("整隻不位移，是頭頂跟著伸縮上下動；{lean}"),
            &format!("每秒 {} 下", n(TALK_BOB_HZ)),
        );
        row(
            "`look`",
            "—",
            &format!("往前傾 {} 度", n(LEAN_DEG)),
            &format!(
                "{} 秒，{}～{} 這段轉去看另一邊",
                n(LOOK_SECS),
                pct(LOOK_AWAY.0),
                pct(LOOK_AWAY.1)
            ),
        );
        row(
            "`doze`",
            &format!("點頭時高 {}", change(-DOZE_SQUASH)),
            &format!("往前點 {} 度", n(DOZE_NOD_DEG)),
            &format!("{} 秒：前半點一下，後半不動", n(DOZE_SECS)),
        );
        row(
            "`yawn`",
            &format!(
                "中間高 {}、寬 {}",
                change(YAWN_STRETCH.1),
                change(-YAWN_STRETCH.0)
            ),
            "—",
            &format!("{} 秒", n(YAWN_SECS)),
        );
        row(
            "`wake`",
            &format!(
                "先高 {}、寬 {}，再高 {}、寬 {}",
                change(-STRETCH.1 * STRETCH_CROUCH_DEPTH),
                change(STRETCH.0 * STRETCH_CROUCH_DEPTH),
                change(STRETCH.1),
                change(-STRETCH.0)
            ),
            "—",
            &format!("{} 秒，前 {} 往下蹲", n(STRETCH_SECS), pct(STRETCH_CROUCH)),
        );
        row(
            "`dizzy`",
            &format!("搖到兩邊時高 {}", change(-DIZZY_SQUASH)),
            &format!(
                "左右搖 ±{} 度，離地最多 {}",
                n(DIZZY_SWAY_DEG),
                pct(DIZZY_LIFT)
            ),
            &format!(
                "{} 秒，每秒 {} 個來回，最後 {} 漸漸站穩",
                n(DIZZY_SECS),
                n(DIZZY_SWAY_HZ),
                pct(1.0 - DIZZY_SETTLE_FROM)
            ),
        );
        row(
            "`eat`",
            &format!(
                "高 0～{}、寬 0～{}",
                change(-EAT_SQUASH.1),
                change(EAT_SQUASH.0)
            ),
            "—",
            &format!("{} 秒，每秒 {} 口", n(EAT_SECS), n(EAT_BITES_PER_SEC)),
        );
        row(
            "`climb`",
            &format!(
                "要跳下來前高 {}（{} 秒）",
                change(-LEAP_WINDUP_SQUASH),
                n(LEAP_WINDUP_SECS)
            ),
            &format!("每步離牆身高的 {}", pct(CLIMB_STEP_AWAY)),
            &format!("每秒 {} 步", n(STEPS_PER_SEC)),
        );

        out += &format!(
            "
- **走路的速度**：散步的快慢每次隨機，是 `speed` 的 {}～{} 倍；小跑步 {} 倍、追東西 {} 倍、去拿點心和球 {} 倍、爬牆 {} 倍。
- **跳躍**：前 {} 蹲著、接著 {} 在空中、最後 {} 落地。蹲到「壓扁」那個比例；離地、著地的瞬間拉長「壓扁」的 {} 倍，
  到最高點恢復原狀；落地再壓扁一次。寬度反向變化，是高度變化的 {} 倍。離地高度照半個正弦波。
- **Zzz**：同時 {} 個，每個飄 {} 秒，間隔 {} 秒。從重心往前「睡姿圖寬的 {} 倍」、離地「睡姿圖高的 {} 倍」的地方冒出來，
  飄到再往前身高的 {} 倍、再往上身高的 {} 倍；大小從身高的 {} 倍變到 {} 倍，角度從往後 {} 度轉到往前 {} 度，淡入再淡出。
- **轉身**：{} 秒，寬度壓到最窄 {}，一半時換面再撐開。寫了 `\"procedural\": false` 的動作直接換面。
",
            n(WALK_SPEED_MUL.0),
            n(WALK_SPEED_MUL.1),
            n(RUN_SPEED_MUL),
            n(CHASE_SPEED_MUL),
            n(FETCH_SPEED_MUL),
            n(CLIMB_SPEED_MUL),
            pct(JUMP_CROUCH),
            pct(1.0 - JUMP_CROUCH - JUMP_LAND),
            pct(JUMP_LAND),
            n(JUMP_STRETCH),
            n(WIDTH_PER_SQUASH),
            ZZZ_COUNT,
            n(ZZZ_CYCLE_SECS),
            n(ZZZ_CYCLE_SECS / ZZZ_COUNT as f32),
            n(ZZZ_FROM.0),
            n(ZZZ_FROM.1),
            n(ZZZ_DRIFT.0),
            n(ZZZ_DRIFT.1),
            n(ZZZ_SIZE),
            n(ZZZ_SIZE + ZZZ_GROW),
            n(ZZZ_TURN_DEG),
            n(ZZZ_TURN_DEG),
            n(TURN_SECS),
            pct(TURN_MIN_WIDTH),
        );
        out
    }

    /// 規範 1.3 的表要跟上面的數字一致。不一致時設 `YOUBAN_DESKTOP_PET_UPDATE_SPEC=1` 再跑一次這條測試，
    /// 它會把規範改好，看過 diff 再 commit。
    #[test]
    fn the_spec_lists_these_numbers() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/pet-pack-spec.md");
        let raw = std::fs::read_to_string(path).expect("read pet-pack-spec.md");
        // Windows 上 git 可能把換行換成 CRLF。
        let crlf = raw.contains("\r\n");
        let doc = raw.replace("\r\n", "\n");
        let (before, rest) = doc.split_once(BEGIN).expect("begin marker in the spec");
        let (current, after) = rest.split_once(END).expect("end marker in the spec");
        let wanted = format!("\n{}\n", spec_section());
        if std::env::var_os(UPDATE_VAR).is_some() {
            let new = format!("{before}{BEGIN}{wanted}{END}{after}");
            let new = if crlf { new.replace('\n', "\r\n") } else { new };
            std::fs::write(path, new).expect("write pet-pack-spec.md");
            return;
        }
        assert!(
            current == wanted,
            "docs/pet-pack-spec.md 1.3 is out of date: run\n  {UPDATE_VAR}=1 cargo test -p petcore the_spec_lists\nand commit the change. It should say:\n{wanted}"
        );
    }
}
