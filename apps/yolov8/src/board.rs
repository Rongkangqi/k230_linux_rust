use crate::{
    detect::{Detection, Settings},
    AppResult,
};
use std::{
    ffi::{c_char, c_int, c_void, CString},
    fs,
    path::Path,
    ptr::NonNull,
};

const WIDTH: usize = 640;
const HEIGHT: usize = 360;
const CLASSES: usize = 80;

extern "C" {
    fn k230_open(
        model: *const c_char,
        video: u32,
        card: u32,
        width: u32,
        height: u32,
        live: u32,
        info: *mut Info,
    ) -> *mut c_void;
    fn k230_close(device: *mut c_void);
    fn k230_capture(device: *mut c_void, pixels: *mut u8, size: usize) -> c_int;
    fn k230_camera_open(video: u32, width: u32, height: u32) -> *mut c_void;
    fn k230_camera_read(camera: *mut c_void, pixels: *mut u8, size: usize) -> c_int;
    fn k230_camera_close(camera: *mut c_void);
    fn k230_infer(
        device: *mut c_void,
        pixels: *const u8,
        length: usize,
        tensor: *mut f32,
        count: usize,
    ) -> c_int;
    fn k230_present(device: *mut c_void, pixels: *const u32, count: usize) -> c_int;
    fn k230_interrupted() -> c_int;
    fn k230_vo_open(card: u32, info: *mut VoInfo) -> *mut c_void;
    fn k230_vo_present(device: *mut c_void) -> c_int;
    fn k230_vo_close(device: *mut c_void);
}

#[repr(C)]
struct VoInfo {
    buffer: *mut u8,
    len: usize,
    stride: u32,
    width: u32,
    height: u32,
}

struct VoDevice(NonNull<c_void>);

impl Drop for VoDevice {
    fn drop(&mut self) {
        // SAFETY: This guard owns the VO handle.
        unsafe { k230_vo_close(self.0.as_ptr()) }
    }
}

pub fn screen_init(card: u32) -> AppResult<()> {
    let mut info = VoInfo {
        buffer: std::ptr::null_mut(),
        len: 0,
        stride: 0,
        width: 0,
        height: 0,
    };
    // SAFETY: The writable VoInfo is valid for the duration of the call.
    let device = unsafe { k230_vo_open(card, &mut info) };
    let device = VoDevice(NonNull::new(device).ok_or("could not open DRM for screen-init")?);
    if info.buffer.is_null() {
        // The SDK's vo_init leaves non-DSI connectors alone.
        return Ok(());
    }
    let stride = info.stride as usize;
    let height = info.height as usize;
    let y_bytes = stride
        .checked_mul(height)
        .ok_or("NV12 luma size overflow")?;
    let uv_bytes = stride
        .checked_mul(height / 2)
        .ok_or("NV12 chroma size overflow")?;
    let bytes = y_bytes.checked_add(uv_bytes).ok_or("NV12 size overflow")?;
    if !height.is_multiple_of(2)
        || stride < info.width as usize
        || bytes > info.len
        || bytes > isize::MAX as usize
    {
        return Err("invalid NV12 framebuffer geometry".into());
    }
    // SAFETY: The bridge owns a writable mapped buffer of at least info.len
    // bytes until the handle is dropped. The plane has yet to be scanned out.
    {
        let frame = unsafe { std::slice::from_raw_parts_mut(info.buffer, bytes) };
        frame[..y_bytes].fill(0);
        frame[y_bytes..].fill(128);
    }
    println!("Display width: {}, height: {}", info.width, info.height);
    // SAFETY: This handle is live, and the mapped framebuffer borrow ended.
    check(
        unsafe { k230_vo_present(device.0.as_ptr()) },
        "black NV12 frame",
    )
}

#[repr(C)]
#[derive(Default)]
struct Info {
    screen_width: u32,
    screen_height: u32,
    model_width: u32,
    model_height: u32,
    candidates: u32,
}

struct Device(NonNull<c_void>);

impl Drop for Device {
    fn drop(&mut self) {
        // SAFETY: The unique non-null handle is owned by this guard.
        unsafe { k230_close(self.0.as_ptr()) }
    }
}

fn check(status: c_int, stage: &str) -> AppResult<()> {
    if status != 0 {
        return Err(format!("{stage} failed ({status}); see device diagnostics").into());
    }
    Ok(())
}

struct Camera(NonNull<c_void>);

impl Drop for Camera {
    fn drop(&mut self) {
        // This guard owns the live capture context.
        unsafe { k230_camera_close(self.0.as_ptr()) };
    }
}

pub fn camera_probe(video: u32, frames: usize) -> AppResult<()> {
    if frames == 0 {
        return Err("camera-probe requires a positive frame count".into());
    }
    let handle = unsafe { k230_camera_open(video, WIDTH as u32, HEIGHT as u32) };
    let camera = Camera(NonNull::new(handle).ok_or("V4L2 startup failed")?);
    let mut planar = vec![0; WIDTH * HEIGHT * 3];
    for index in 0..frames {
        // The bridge copies the frame into this buffer and returns it to V4L2.
        let status =
            unsafe { k230_camera_read(camera.0.as_ptr(), planar.as_mut_ptr(), planar.len()) };
        check(status, "capture probe")?;
        let checksum = planar.iter().fold(0x811c9dc5u32, |hash, byte| {
            (hash ^ u32::from(*byte)).wrapping_mul(0x01000193)
        });
        println!(
            "frame={index} bytes={} fnv1a32={checksum:08x}",
            planar.len()
        );
    }
    Ok(())
}

pub fn still(args: &[String]) -> AppResult<()> {
    if !(2..=3).contains(&args.len()) {
        return Err("still-rgb <model.kmodel> <rgb-planar-640x360.raw> [tensor.f32]".into());
    }
    let model = CString::new(args[0].as_bytes())?;
    let image = fs::read(&args[1])?;
    if image.len() != WIDTH * HEIGHT * 3 {
        return Err("expected 640x360 planar RGB8 (R, G and B planes)".into());
    }
    let mut info = Info::default();
    // SAFETY: The model path is NUL-terminated and info is writable.
    let handle = unsafe {
        k230_open(
            model.as_ptr(),
            0,
            0,
            WIDTH as u32,
            HEIGHT as u32,
            0,
            &mut info,
        )
    };
    let device = Device(NonNull::new(handle).ok_or("nncase initialization failed")?);
    let settings = settings(&info)?;
    let mut tensor = vec![0.0; (4 + CLASSES) * info.candidates as usize];
    // SAFETY: FFI reads image and writes tensor for this call only.
    check(
        unsafe {
            k230_infer(
                device.0.as_ptr(),
                image.as_ptr(),
                image.len(),
                tensor.as_mut_ptr(),
                tensor.len(),
            )
        },
        "inference",
    )?;
    println!("class,score,x,y,width,height");
    for hit in settings.decode(&tensor)? {
        println!("{}", hit.csv());
    }
    if let Some(path) = args.get(2) {
        let bytes: Vec<u8> = tensor
            .iter()
            .flat_map(|value| value.to_le_bytes())
            .collect();
        fs::write(path, bytes)?;
    }
    Ok(())
}

fn settings(info: &Info) -> AppResult<Settings> {
    if !(1..=25_200).contains(&info.candidates) {
        return Err("unsupported output tensor".into());
    }
    Ok(Settings::new(
        (info.model_width as usize, info.model_height as usize),
        (WIDTH, HEIGHT),
        CLASSES,
        0.5,
        0.6,
    )?)
}

pub fn run(args: &[String]) -> AppResult<()> {
    if !(4..=5).contains(&args.len()) {
        return Err(
            "live <model.kmodel> <video-number> <drm-card-number> <frames> [record-dir]".into(),
        );
    }
    let model = CString::new(args[0].as_bytes())?;
    let video = args[1].parse()?;
    let card = args[2].parse()?;
    let limit: usize = args[3].parse()?;
    let record_dir = args.get(4).map(Path::new);
    if let Some(dir) = record_dir {
        if limit == 0 {
            return Err("recording requires a finite frame count".into());
        }
        fs::create_dir_all(dir)?;
    }
    let mut info = Info::default();
    // SAFETY: The model path is NUL-terminated and info is writable for this call.
    let device = unsafe {
        k230_open(
            model.as_ptr(),
            video,
            card,
            WIDTH as u32,
            HEIGHT as u32,
            1,
            &mut info,
        )
    };
    let device =
        Device(NonNull::new(device).ok_or("camera, screen or nncase initialization failed")?);
    let handle = device.0.as_ptr();
    let size = (info.screen_width as usize, info.screen_height as usize);
    if !(1..=4096).contains(&size.0) || !(1..=4096).contains(&size.1) {
        return Err("unsupported screen size".into());
    }
    let settings = settings(&info)?;
    eprintln!(
        "video{video} {WIDTH}x{HEIGHT}, card{card} {}x{}, model {}x{}",
        size.0, size.1, info.model_width, info.model_height
    );
    let mut planar = vec![0; WIDTH * HEIGHT * 3];
    let mut tensor = vec![0.0; (4 + CLASSES) * info.candidates as usize];
    let mut screen = vec![0; size.0 * size.1];
    let mut frame = 0;
    let mut timeouts = 0;
    // SAFETY: All buffers passed to the bridge belong to this loop. Their
    // lengths are passed in elements and the bridge never retains a pointer.
    while (limit == 0 || frame < limit) && unsafe { k230_interrupted() } == 0 {
        let status = unsafe { k230_capture(handle, planar.as_mut_ptr(), planar.len()) };
        if status == 1 {
            timeouts += 1;
            if timeouts >= 5 {
                return Err("camera timed out five times".into());
            }
            continue;
        }
        check(status, "capture")?;
        timeouts = 0;
        check(
            unsafe {
                k230_infer(
                    handle,
                    planar.as_ptr(),
                    planar.len(),
                    tensor.as_mut_ptr(),
                    tensor.len(),
                )
            },
            "inference",
        )?;
        let hits = settings.decode(&tensor)?;
        render(&planar, &hits, &mut screen, size);
        check(
            unsafe { k230_present(handle, screen.as_ptr(), screen.len()) },
            "DRM commit",
        )?;
        if let Some(dir) = record_dir {
            let prefix = format!("frame-{frame:05}");
            let bytes: Vec<u8> = tensor
                .iter()
                .flat_map(|value| value.to_le_bytes())
                .collect();
            fs::write(dir.join(format!("{prefix}.f32")), bytes)?;
            let mut csv = String::from("class,score,x,y,width,height\n");
            for hit in &hits {
                csv.push_str(&hit.csv());
                csv.push('\n');
            }
            fs::write(dir.join(format!("{prefix}.csv")), csv)?;
        }
        if limit != 0 {
            for hit in &hits {
                println!("{frame},{}", hit.csv());
            }
        }
        frame += 1;
    }
    eprintln!("frames presented: {frame}");
    Ok(())
}

fn render(planar: &[u8], hits: &[Detection], pixels: &mut [u32], (width, height): (usize, usize)) {
    let plane = WIDTH * HEIGHT;
    let preview_w = width.min(height * WIDTH / HEIGHT).max(1);
    let preview_h = height.min(width * HEIGHT / WIDTH).max(1);
    let left = (width - preview_w) / 2;
    let top = (height - preview_h) / 2;
    for y in 0..preview_h {
        for x in 0..preview_w {
            let src = (y * HEIGHT / preview_h) * WIDTH + x * WIDTH / preview_w;
            let r = u32::from(planar[src]);
            let g = u32::from(planar[src + plane]);
            let b = u32::from(planar[src + plane * 2]);
            pixels[(top + y) * width + left + x] = 0xff000000 | r << 16 | g << 8 | b;
        }
    }
    for hit in hits {
        let x0 = i64::from(hit.x).max(0);
        let y0 = i64::from(hit.y).max(0);
        let x1 = (i64::from(hit.x) + i64::from(hit.width)).min(WIDTH as i64);
        let y1 = (i64::from(hit.y) + i64::from(hit.height)).min(HEIGHT as i64);
        if x1 <= x0 || y1 <= y0 {
            continue;
        }
        let x0 = left + x0 as usize * preview_w / WIDTH;
        let y0 = top + y0 as usize * preview_h / HEIGHT;
        let x1 = left + (x1 as usize - 1) * preview_w / WIDTH;
        let y1 = top + (y1 as usize - 1) * preview_h / HEIGHT;
        let color = 0xff22ff40;
        for x in x0..=x1 {
            pixels[y0 * width + x] = color;
            pixels[y1 * width + x] = color;
        }
        for y in y0..=y1 {
            pixels[y * width + x0] = color;
            pixels[y * width + x1] = color;
        }
    }
}
