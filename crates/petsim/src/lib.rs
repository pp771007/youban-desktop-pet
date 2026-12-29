//! 桌寵怎麼動、每一格畫什麼、畫在哪：柚伴本體（`petcore`）與預覽工具（`petplay`）共用，
//! 兩邊演出來的才會一樣。這裡只算，不碰作業系統；把圖貼到畫面上由兩邊各自的繪圖層做。

pub mod behavior;
pub mod compose;
pub mod easing;
pub mod effects;
pub mod geom;
pub mod motion;
pub mod sheet;
pub mod stage;
pub mod toy;
