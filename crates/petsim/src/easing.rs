//! 動畫的緩動曲線。彈跳那條的數字來自 `design/tokens.json`（設計參數的唯一來源）。

use std::sync::LazyLock;

use serde_json::Value;

static SPRING: LazyLock<[f32; 4]> = LazyLock::new(|| {
    let tokens: Value =
        serde_json::from_str(include_str!("../../../design/tokens.json")).expect("tokens.json");
    std::array::from_fn(|i| {
        tokens["motion"]["spring"][i]
            .as_f64()
            .expect("motion.spring") as f32
    })
});

/// 彈一下再停的曲線（中間會超過 1），`t` 0～1。
pub fn spring(t: f32) -> f32 {
    ease(*SPRING, t)
}

/// 三次貝茲緩動曲線（CSS `cubic-bezier` 同一種參數），`t` 0～1。
pub fn ease([x1, y1, x2, y2]: [f32; 4], t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    // 用二分法從 x 反求參數 u，再算 y。
    let bez = |a: f32, b: f32, u: f32| {
        3.0 * a * u * (1.0 - u).powi(2) + 3.0 * b * u * u * (1.0 - u) + u.powi(3)
    };
    let (mut lo, mut hi) = (0.0f32, 1.0f32);
    for _ in 0..24 {
        let mid = (lo + hi) / 2.0;
        if bez(x1, x2, mid) < t {
            lo = mid
        } else {
            hi = mid
        }
    }
    bez(y1, y2, (lo + hi) / 2.0)
}
