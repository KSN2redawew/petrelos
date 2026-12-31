// SPDX-License-Identifier: GPL-3.0-or-later
//! Pictures without a window.

use std::error::Error;
use std::fs::{File, create_dir_all};
use std::path::Path;

use ash::vk;
use petrel_render::{Renderer, Scene, Target, Text};
use petrel_shell::{Charge, Health, Shell, WIDTH};

use crate::vulkan::{Context, host_buffer};

const SIZE: (u32, u32) = (1440, 3168);
const STATES: [&str; 37] = [
    "lock",
    "asking",
    "unlocking",
    "home",
    "opening",
    "alert",
    "beside",
    "recents",
    "pulling",
    "controls",
    "clock",
    "stopwatch",
    "timer",
    "notes",
    "writing",
    "draw",
    "calendar",
    "calculator",
    "monitor",
    "glide",
    "test",
    "touch",
    "flying",
    "settings",
    "display",
    "look",
    "wallpaper",
    "movement",
    "locking",
    "passcode",
    "time",
    "developer",
    "about",
    "power",
    "wifi",
    "wifi-password",
    "controls-wifi",
];

const EXAMPLES: [(&str, &str); 4] = [
    ("Processor", "41 °C"),
    ("Graphics", "44 °C"),
    ("Memory used", "0.6 of 14.8 GB"),
    ("Screen", "1440 x 3168"),
];

pub fn save(folder: &Path, states: &[String]) -> Result<(), Box<dyn Error>> {
    create_dir_all(folder)?;
    let states: Vec<&str> = if states.is_empty() {
        STATES.to_vec()
    } else {
        states.iter().map(String::as_str).collect()
    };
    let context = Context::new(None)?;
    let device = &context.device;
    let format = vk::Format::R8G8B8A8_UNORM;
    let density = SIZE.0 as f32 / WIDTH;
    let mut renderer = Renderer::new(&context.gpu(), SIZE, density, format)?;
    let mut text = Text::new();
    let mut scene = Scene::default();
    let extent = vk::Extent3D {
        width: SIZE.0,
        height: SIZE.1,
        depth: 1,
    };
    // SAFETY: the handles are made here from one device, used one frame at a time, and destroyed after
    // the device is idle.
    unsafe {
        let info = vk::ImageCreateInfo::default()
            .image_type(vk::ImageType::TYPE_2D)
            .format(format)
            .extent(extent)
            .mip_levels(1)
            .array_layers(1)
            .samples(vk::SampleCountFlags::TYPE_1)
            .usage(vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::TRANSFER_SRC);
        let image = device.create_image(&info, None)?;
        let needs = device.get_image_memory_requirements(image);
        let memory = context.allocate(needs, vk::MemoryPropertyFlags::DEVICE_LOCAL)?;
        device.bind_image_memory(image, memory, 0)?;
        let layers = vk::ImageSubresourceLayers {
            aspect_mask: vk::ImageAspectFlags::COLOR,
            mip_level: 0,
            base_array_layer: 0,
            layer_count: 1,
        };
        let view = device.create_image_view(
            &vk::ImageViewCreateInfo::default()
                .image(image)
                .view_type(vk::ImageViewType::TYPE_2D)
                .format(format)
                .subresource_range(vk::ImageSubresourceRange {
                    aspect_mask: vk::ImageAspectFlags::COLOR,
                    base_mip_level: 0,
                    level_count: 1,
                    base_array_layer: 0,
                    layer_count: 1,
                }),
            None,
        )?;
        let bytes = SIZE.0 as usize * SIZE.1 as usize * 4;
        let (buffer, buffer_memory, map) = host_buffer(&context, bytes as u64)?;
        let target = Target {
            image,
            view,
            layout: vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
        };
        for state in states {
            let mut shell = Shell::new();
            if !shell.pose(state) {
                return Err(format!("there is no state {state}").into());
            }
            // The same moment in every picture, and examples of what a phone measures.
            shell.set_time(0.0, Some(1_798_744_500));
            shell.set_readings(
                EXAMPLES
                    .map(|(name, value)| (name.to_owned(), value.to_owned()))
                    .into(),
            );
            shell.set_health(Health {
                cores: vec![0.42, 0.18, 0.09, 0.31, 0.05, 0.12, 0.77, 0.22],
                graphics: Some(0.38),
                graphics_speed: Some(660.0),
                processor_heat: Some(41.0),
                graphics_heat: Some(44.0),
                memory: Some((0.6, 14.8)),
            });
            shell.set_charge(Some(Charge {
                percent: 64,
                charging: state.starts_with("controls"),
            }));
            // What comes in with a movement has arrived.
            for i in 1..=90 {
                shell.set_time(f64::from(i) / 120.0, Some(1_798_744_500));
                shell.frame(1.0 / 120.0, &mut scene, &mut text, SIZE);
            }
            let commands = context.begin(0)?;
            renderer.record(commands, 0, &scene, &mut text, &target);
            let region = vk::BufferImageCopy::default()
                .image_subresource(layers)
                .image_extent(extent);
            device.cmd_copy_image_to_buffer(
                commands,
                image,
                vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                buffer,
                &[region],
            );
            device.end_command_buffer(commands)?;
            let info = vk::SubmitInfo::default().command_buffers(std::slice::from_ref(&commands));
            device.queue_submit(context.queue, &[info], vk::Fence::null())?;
            device.queue_wait_idle(context.queue)?;
            let pixels = std::slice::from_raw_parts(map, bytes);
            let path = folder.join(format!("{state}.png"));
            let mut encoder = png::Encoder::new(File::create(&path)?, SIZE.0, SIZE.1);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_compression(png::Compression::Fast);
            encoder.write_header()?.write_image_data(pixels)?;
            let time = renderer.gpu_time(0).unwrap_or(0.0);
            println!("{state}: {time:.2} ms on {}", context.name);
        }
        device.destroy_buffer(buffer, None);
        device.free_memory(buffer_memory, None);
        device.destroy_image_view(view, None);
        device.destroy_image(image, None);
        device.free_memory(memory, None);
    }
    Ok(())
}
