//! `petplay <pet folder> <output folder> [action] [--dpi N]`：在任何系統上把桌寵包的每個動作演一遍，
//! 每秒 25 格輸出成透明底的 PNG 序列（`<輸出>/<動作>/000.png`…），跟 `Youban.exe --frames` 的一樣。
//! 動作、時間軸、縮放、對齊、拉長、甩動、點心都是 `petsim` 那一份（柚伴本體也用它），這裡只有把圖貼上去。
//! 印出來的字用英文：做桌寵包的人不一定看得懂中文。

mod raster;

use std::error::Error;
use std::path::PathBuf;
use std::process::ExitCode;
use std::{env, fs};

use petkit::config::Config;
use petkit::pack;
use petsim::stage::{self, Play};

const BASE_DPI: u32 = 96;

const USAGE: &str = "\
usage: petplay <pet folder> <output folder> [action] [--dpi N]
  Plays the pet's actions with the engine's own code and writes them as 25 fps PNG frames:
  <output folder>/<action>/000.png, 001.png, ...
  action  only the actions whose name contains this text, e.g. sleep (default: all of them)
  --dpi   96 = normal size (default), 192 = twice as big
  petplay --list prints the action names.";

struct Args {
    pet: PathBuf,
    out: PathBuf,
    only: Option<String>,
    dpi: u32,
}

fn parse(mut args: impl Iterator<Item = String>) -> Option<Args> {
    let mut plain = Vec::new();
    let mut dpi = BASE_DPI;
    while let Some(a) = args.next() {
        match a.as_str() {
            "--dpi" => dpi = args.next()?.parse().ok().filter(|d| *d > 0)?,
            _ if a.starts_with("--") => return None,
            _ => plain.push(a),
        }
    }
    let mut plain = plain.into_iter();
    let (pet, out, only) = (plain.next()?, plain.next()?, plain.next());
    plain.next().is_none().then(|| Args {
        pet: pet.into(),
        out: out.into(),
        only: only.filter(|o| !o.is_empty()),
        dpi,
    })
}

fn play(args: &Args) -> Result<(), Box<dyn Error>> {
    let pack = pack::load(&args.pet).map_err(|e| {
        format!(
            "the engine refuses {}: {e} (scripts/art/checkpack.py says why in English)",
            args.pet.display()
        )
    })?;
    let px_per_dip = args.dpi as f32 / BASE_DPI as f32;
    let height = Config::default().size_dip as f32 * px_per_dip;
    let sprites = raster::load_pet(&pack, height, args.dpi)?;
    let mut painter = raster::SoftPainter::default();
    let mut found = false;
    for script in stage::scripts() {
        if args.only.as_ref().is_some_and(|o| !script.name.contains(o)) {
            continue;
        }
        found = true;
        let dir = args.out.join(script.name);
        fs::create_dir_all(&dir)?;
        let mut play = Play::new(&script, &pack, &sprites, px_per_dip);
        play.begin();
        for i in 0..play.frames() {
            play.step::<image::ImageError>(&mut ());
            let picture = play.paint(&mut painter, &mut ())?;
            raster::save(picture, &dir.join(format!("{i:03}.png")))?;
        }
        println!("{} ({} frames)", script.name, play.frames());
    }
    if found {
        Ok(())
    } else {
        Err("no action has that name (petplay --list prints them)".into())
    }
}

fn main() -> ExitCode {
    if env::args().nth(1).as_deref() == Some("--list") {
        for script in stage::scripts() {
            println!("{}", script.name);
        }
        return ExitCode::SUCCESS;
    }
    let Some(args) = parse(env::args().skip(1)) else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    match play(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
