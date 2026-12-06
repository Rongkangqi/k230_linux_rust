use std::{env, error::Error, fs, process::ExitCode};

#[cfg(feature = "board")]
mod board;
mod detect;

type AppResult<T> = Result<T, Box<dyn Error>>;

fn run() -> AppResult<()> {
    let args: Vec<String> = env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("replay") if args.len() == 8 => {
            let bytes = fs::read(&args[1])?;
            let (chunks, remainder) = bytes.as_chunks::<4>();
            if !remainder.is_empty() {
                return Err("tensor must contain little-endian f32 values".into());
            }
            let tensor: Vec<f32> = chunks.iter().copied().map(f32::from_le_bytes).collect();
            let model_size = args[2].parse()?;
            let width = args[3].parse()?;
            let height = args[4].parse()?;
            let classes = args[5].parse()?;
            let settings = detect::Settings::new(
                (model_size, model_size),
                (width, height),
                classes,
                args[6].parse()?,
                args[7].parse()?,
            )?;
            println!("class,score,x,y,width,height");
            for hit in settings.decode(&tensor)? {
                println!("{}", hit.csv());
            }
        }
        #[cfg(feature = "board")]
        Some("live") => board::run(&args[1..])?,
        #[cfg(feature = "board")]
        Some("screen-init") if args.len() == 2 => board::screen_init(args[1].parse()?)?,
        #[cfg(feature = "board")]
        Some("camera-probe") if args.len() == 3 => {
            board::camera_probe(args[1].parse()?, args[2].parse()?)?
        }
        #[cfg(feature = "board")]
        Some("still-rgb") => board::still(&args[1..])?,
        None | Some("--help") | Some("-h") => {
            println!(
                "replay <tensor.f32> <model-size> <width> <height> <classes> <confidence> <iou>"
            );
            #[cfg(feature = "board")]
            {
                println!("live <model.kmodel> <video-number> <drm-card-number> <frames:0=continuous> [record-dir]");
                println!("screen-init <drm-card-number>");
                println!("camera-probe <video-number> <frames>");
                println!("still-rgb <model.kmodel> <rgb-planar-640x360.raw> [tensor.f32]");
            }
        }
        _ => return Err("invalid command; see --help".into()),
    }
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("k230-yolov8: {error}");
            ExitCode::FAILURE
        }
    }
}
