// SPDX-License-Identifier: GPL-3.0-or-later
//! Draws with the GPU, on the screen or into memory, to test a phone.

mod painter;
mod scene;
mod times;

use std::error::Error;
use std::os::fd::AsFd;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use petrel_display::{Fences, Screen, Turn, Which};
use petrel_gpu::ash::vk;
use petrel_gpu::{Format, Gpu, LINEAR, Options, SharedImage, wait_for_sync_file};
use rustix::event::{PollFd, PollFlags, Timespec, poll};

use painter::Painter;
use scene::{ALLOWED, Scene};
use times::{Durations, Frames};

const USAGE: &str = "\
petrel-gpu-demo info        open the GPU and describe it
petrel-gpu-demo offscreen   draw into memory, and compare every pixel with the CPU's
petrel-gpu-demo show        draw on the screen
    seconds=10      how long to show it
    hertz=120       the highest refresh rate to use
    shapes=300      how many shapes to draw
    blur=24         pixels that the blur reaches to each side, at a quarter of the size
    size=1440x3168  of the picture, for offscreen
    save=PATH       store the last picture as a PPM file, for offscreen
    format=XR24     XR24, AR24, XB24 or AB24; compressed pictures need XB24 or AB24
    compressed      let the GPU choose any layout that the display takes, not plain rows
    wait            let the CPU wait for the GPU, not the display
    virtual         use a virtual screen instead of the built-in one
    sysmem          tell Mesa's Turnip not to draw in tiles (TU_DEBUG=sysmem)
    driver=PATH     use this Vulkan driver file (or PETREL_VULKAN_DRIVER)
    device=NAME     use the GPU with this in its name
    NAME=VALUE      set an environment variable, if NAME is in capitals";

/// One on screen, one queued, one to draw into.
const IMAGES: usize = 3;

struct Arguments {
    command: String,
    seconds: u32,
    hertz: u32,
    shapes: usize,
    blur: u32,
    size: (u32, u32),
    save: Option<PathBuf>,
    format: Format,
    compressed: bool,
    wait: bool,
    which: Which,
    driver: Option<PathBuf>,
    device: Option<String>,
    variables: Vec<(String, String)>,
}

impl Arguments {
    fn parse(arguments: impl Iterator<Item = String>) -> Result<Self, String> {
        let mut found = Self {
            command: String::new(),
            seconds: 10,
            hertz: 120,
            shapes: 300,
            blur: 24,
            size: (1440, 3168),
            save: None,
            format: Format::Xrgb8888,
            compressed: false,
            wait: false,
            which: Which::BuiltIn,
            driver: None,
            device: None,
            variables: Vec::new(),
        };
        for argument in arguments {
            let bad = || format!("cannot use {argument}\n{USAGE}");
            let number = |text: &str| text.parse::<u32>().map_err(|_| bad());
            match argument.split_once('=') {
                None => match argument.as_str() {
                    "compressed" => found.compressed = true,
                    "wait" => found.wait = true,
                    "virtual" => found.which = Which::Virtual,
                    "sysmem" => found
                        .variables
                        .push(("TU_DEBUG".to_owned(), "sysmem".to_owned())),
                    "info" | "offscreen" | "show" if found.command.is_empty() => {
                        found.command = argument;
                    }
                    _ => return Err(bad()),
                },
                Some(("seconds", value)) => found.seconds = number(value)?,
                Some(("hertz", value)) => found.hertz = number(value)?,
                Some(("shapes", value)) => found.shapes = number(value)?.min(100_000) as usize,
                Some(("blur", value)) => found.blur = number(value)?.min(1000),
                Some(("size", value)) => {
                    let (width, height) = value.split_once('x').ok_or_else(bad)?;
                    found.size = (number(width)?, number(height)?);
                    if !(1..=16384).contains(&found.size.0) || !(1..=16384).contains(&found.size.1)
                    {
                        return Err(bad());
                    }
                }
                Some(("format", value)) => {
                    let code = |format: &Format| format.fourcc().to_le_bytes() == value.as_bytes();
                    found.format = Format::ALL.into_iter().find(code).ok_or_else(bad)?;
                }
                Some(("save", value)) => found.save = Some(value.into()),
                Some(("driver", value)) => found.driver = Some(value.into()),
                Some(("device", value)) => found.device = Some(value.to_owned()),
                Some((name, value))
                    if name.starts_with(|c: char| c.is_ascii_uppercase())
                        && !name.contains(|c: char| c.is_ascii_lowercase()) =>
                {
                    found.variables.push((name.to_owned(), value.to_owned()));
                }
                _ => return Err(bad()),
            }
        }
        if found.command.is_empty() {
            return Err(USAGE.to_owned());
        }
        Ok(found)
    }
}

fn main() -> ExitCode {
    let arguments = match Arguments::parse(std::env::args().skip(1)) {
        Ok(arguments) => arguments,
        Err(text) => {
            eprintln!("{text}");
            return ExitCode::from(2);
        }
    };
    for (name, value) in &arguments.variables {
        // SAFETY: this is still the program's only thread.
        unsafe { std::env::set_var(name, value) };
    }
    match run(&arguments) {
        Ok(()) => {
            println!("ok: {} finished", arguments.command);
            ExitCode::SUCCESS
        }
        Err(error) => {
            println!("FAILED: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run(arguments: &Arguments) -> Result<(), Box<dyn Error>> {
    let began = Instant::now();
    let gpu = Gpu::open(Options {
        driver: arguments.driver.clone(),
        device: arguments.device.clone(),
        ..Options::default()
    })?;
    println!("GPU opened after {} ms", began.elapsed().as_millis());
    describe(&gpu, arguments.command == "info");
    match arguments.command.as_str() {
        "offscreen" => offscreen(&gpu, arguments),
        "show" => show(&gpu, arguments),
        _ => Ok(()),
    }
}

fn describe(gpu: &Gpu, everything: bool) {
    let properties = gpu.properties();
    let name = properties.device_name_as_c_str().unwrap_or_default();
    let version = |v| {
        let (major, minor) = (vk::api_version_major(v), vk::api_version_minor(v));
        format!("{major}.{minor}.{}", vk::api_version_patch(v))
    };
    let (driver, info, conforms) = gpu.driver();
    println!(
        "GPU: {}, vendor {:#x}, device {:#x}",
        name.to_string_lossy(),
        properties.vendor_id,
        properties.device_id
    );
    println!(
        "driver: {driver}, {info}; Vulkan {}, conforms to {conforms}",
        version(properties.api_version)
    );
    println!(
        "sync files: export {}, import {}",
        gpu.exports_sync_files(),
        gpu.imports_sync_files()
    );
    for format in Format::ALL {
        match gpu.modifiers(format, (1440, 3168), usage()) {
            Ok(modifiers) => println!("shares {format:?} as {}", hex(&modifiers)),
            Err(error) => println!("shares {format:?}: {error}"),
        }
    }
    if !everything {
        return;
    }
    let limits = &properties.limits;
    println!(
        "limits: pictures {}, attachments {}x{}, push constants {} bytes, clock step {} ns",
        limits.max_image_dimension2_d,
        limits.max_framebuffer_width,
        limits.max_framebuffer_height,
        limits.max_push_constants_size,
        limits.timestamp_period
    );
    let names: Vec<_> = gpu
        .extensions()
        .map(|name| name.to_string_lossy())
        .collect();
    println!("{} extensions: {}", names.len(), names.join(" "));
}

fn usage() -> vk::ImageUsageFlags {
    vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::TRANSFER_SRC
}

/// Draws the scene at a few moments, into every slot, and compares it with the CPU's picture.
fn offscreen(gpu: &Gpu, arguments: &Arguments) -> Result<(), Box<dyn Error>> {
    let (width, height) = arguments.size;
    let usable = gpu.modifiers(arguments.format, arguments.size, usage())?;
    let modifiers = match arguments.compressed {
        true => usable.into_iter().filter(|&m| m != LINEAR).collect(),
        false => vec![LINEAR],
    };
    if modifiers.is_empty() {
        return Err("the GPU shares this format only as plain rows".into());
    }
    let images = (0..IMAGES)
        .map(|_| gpu.shared_image(arguments.format, arguments.size, usage(), &modifiers))
        .collect::<Result<Vec<_>, _>>()?;
    print_layout(&images[0]);
    let mut scene = Scene::new(arguments.size, arguments.shapes, arguments.blur);
    let size = images[0].size();
    let format = arguments.format.vulkan();
    let mut painter = Painter::new(gpu, size, format, IMAGES, arguments.shapes)?;

    let red_first = format == vk::Format::R8G8B8A8_UNORM;
    let mut wrong = 0;
    for (slot, image) in images.iter().enumerate() {
        scene.set_time(slot as f32 * 1.7);
        painter.draw(slot, image, &scene, false)?;
        let time = painter.finish(slot)?;
        let expected = scene.reference();
        let mut check = |how: &str, pixels: &[u8]| {
            let found = scene::compare(pixels, red_first, &expected, width as usize);
            println!(
                "picture {slot}, {how}: largest difference {} of 255, {} of {} pixels off by more than {ALLOWED}{}",
                found.largest,
                found.wrong,
                width as usize * height as usize,
                found
                    .area
                    .map_or(String::new(), |[left, top, right, bottom]| {
                        format!(", between {left},{top} and {right},{bottom}")
                    }),
            );
            wrong += found.wrong;
        };
        let pixels = gpu.read(image)?;
        check("copied by the GPU", &pixels);
        if let Some(path) = &arguments.save {
            let mut file = format!("P6 {width} {height} 255\n").into_bytes();
            for &[a, b, c, _] in pixels.as_chunks::<4>().0 {
                file.extend(if red_first { [a, b, c] } else { [c, b, a] });
            }
            std::fs::write(path, file).map_err(|e| format!("{}: {e}", path.display()))?;
        }
        if image.modifier() == LINEAR {
            check("read as the display does", &image.read_memory()?);
        }
        let time = time.map_or("unknown".to_owned(), |time| format!("{time:.2?}"));
        println!("picture {slot}: GPU time {time}");
    }
    match wrong {
        0 => Ok(()),
        _ => Err("the pictures are wrong".into()),
    }
}

fn print_layout(image: &SharedImage) {
    println!(
        "pictures: {:?}, layout {:#x}, {} bytes per row, from byte {}",
        image.format(),
        image.modifier(),
        image.stride(),
        image.offset()
    );
}

fn show(gpu: &Gpu, arguments: &Arguments) -> Result<(), Box<dyn Error>> {
    let mut screen = Screen::open_for_images(arguments.which, arguments.hertz)?;
    let (width, height) = screen.size();
    let size = (u32::try_from(width)?, u32::try_from(height)?);
    println!("screen: {width}x{height} at {} Hz", screen.refresh_rate());

    let format = arguments.format;
    let shown: Vec<u64> = screen
        .formats()?
        .into_iter()
        .filter(|&(fourcc, _)| fourcc == format.fourcc())
        .map(|(_, modifier)| modifier)
        .collect();
    println!("the display takes {format:?} as {}", hex(&shown));
    let modifiers = match arguments.compressed {
        false => vec![LINEAR],
        true => {
            let drawn = gpu.modifiers(format, size, usage())?;
            let both = |modifier: &u64| *modifier != LINEAR && shown.contains(modifier);
            drawn.into_iter().filter(both).collect()
        }
    };
    if modifiers.is_empty() {
        return Err("the GPU and the display share no compressed layout for this format".into());
    }

    let mut images = Vec::with_capacity(IMAGES);
    for _ in 0..IMAGES {
        let image = gpu.shared_image(format, size, usage(), &modifiers)?;
        let number = screen.import(&petrel_display::Image {
            memory: image.as_fd(),
            fourcc: format.fourcc(),
            modifier: image.modifier(),
            stride: image.stride(),
            offset: image.offset(),
        })?;
        assert_eq!(number, images.len(), "pictures are numbered in order");
        images.push(image);
    }
    print_layout(&images[0]);
    let fences = screen.fences();
    let display_waits = !arguments.wait && fences != Fences::None && gpu.exports_sync_files();
    println!(
        "waiting for the GPU: {}",
        match display_waits {
            true => format!("the display, with fences ({fences:?})"),
            false => "the CPU".to_owned(),
        }
    );

    let mut scene = Scene::new(size, arguments.shapes, arguments.blur);
    let extent = images[0].size();
    let mut painter = Painter::new(gpu, extent, format.vulkan(), IMAGES, arguments.shapes)?;
    let expected = arguments.seconds as usize * (screen.refresh_rate() as usize + 10);
    let mut frames = Frames::new(screen.refresh_rate());
    let mut cpu = Durations::new(expected);
    let mut gpu_times = Durations::new(expected);
    let mut free = Vec::with_capacity(IMAGES);
    free.extend((0..IMAGES).rev());

    let began = Instant::now();
    let limit = Duration::from_secs(arguments.seconds.into());
    while began.elapsed() < limit {
        let start = Instant::now();
        let next = free.pop().ok_or("no picture is free")?;
        if let Some(time) = painter.finish(next)? {
            gpu_times.add(time);
        }
        scene.set_time(began.elapsed().as_secs_f32());
        let mut fence = painter.draw(next, &images[next], &scene, display_waits)?;
        let mut waited = Duration::ZERO;
        if !display_waits {
            let start = Instant::now();
            painter.finish(next)?;
            waited = start.elapsed();
            fence = None;
        }
        let fence = fence.as_ref().map(|fence| fence.as_fd());
        if frames.shown == 0 {
            screen.start_image(next, fence)?;
        } else {
            screen.show_image(next, fence)?;
        }
        cpu.add(start.elapsed().saturating_sub(waited));

        let turn = wait_for_turn(&mut screen).map_err(|error| {
            let state = match fence {
                Some(fence) => match wait_for_sync_file(fence, Duration::ZERO) {
                    Ok(true) => "the GPU is done with it".to_owned(),
                    Ok(false) => "the GPU is still drawing it".to_owned(),
                    Err(error) => error.to_string(),
                },
                None => "it was finished before".to_owned(),
            };
            format!("frame {}: {error}; {state}", frames.shown)
        })?;
        if frames.shown == 0 {
            println!("first frame after {} ms", began.elapsed().as_millis());
        }
        frames.add(turn.at);
        free.extend(turn.free);
    }
    println!("{}", frames.summary());
    println!("CPU: {}", cpu.summary());
    println!("GPU: {}", gpu_times.summary());
    // First the painter, which waits for the GPU, then the screen, then the pictures.
    drop(painter);
    drop(screen);
    drop(images);
    Ok(())
}

/// Waits until the queued picture is on the screen, for at most 2 seconds.
fn wait_for_turn(screen: &mut Screen) -> Result<Turn, Box<dyn Error>> {
    let limit = Timespec {
        tv_sec: 2,
        tv_nsec: 0,
    };
    loop {
        let mut sources = [PollFd::new(&*screen, PollFlags::IN)];
        if rustix::io::retry_on_intr(|| poll(&mut sources, Some(&limit)))? == 0 {
            return Err("no answer from the display for 2 s".into());
        }
        if let Some(turn) = screen.turned()? {
            return Ok(turn);
        }
    }
}

fn hex(numbers: &[u64]) -> String {
    let numbers: Vec<_> = numbers
        .iter()
        .map(|number| format!("{number:#x}"))
        .collect();
    format!("[{}]", numbers.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Result<Arguments, String> {
        Arguments::parse(text.split_whitespace().map(str::to_owned))
    }

    #[test]
    fn arguments() {
        let found = parse("show seconds=5 format=XB24 compressed sysmem MESA_DEBUG=x").unwrap();
        assert_eq!((found.seconds, found.hertz), (5, 120));
        assert_eq!(found.format, Format::Xbgr8888);
        assert!(found.compressed && !found.wait);
        assert_eq!(found.variables[0], ("TU_DEBUG".into(), "sysmem".into()));
        assert_eq!(found.variables[1], ("MESA_DEBUG".into(), "x".into()));
        for wrong in [
            "",
            "seconds=5",
            "show show",
            "show size=0x5",
            "show path=x",
            "show format=X",
        ] {
            assert!(parse(wrong).is_err(), "{wrong:?}");
        }
    }
}
