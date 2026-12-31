// SPDX-License-Identifier: GPL-3.0-or-later
//! Draws the scene with the GPU, in five passes: the shapes, the shrunk picture, the blur along
//! rows and along columns, and all of it together into the picture for the screen.

use std::io::Cursor;
use std::os::fd::OwnedFd;
use std::time::Duration;

use petrel_gpu::ash::{self, vk};
use petrel_gpu::{Error, Gpu, HostBuffer, Image, Result, Semaphore, SharedImage, Step, Timeline};

use crate::scene::{BACKGROUND, Scene, Shape};

/// All of the scene's own pictures have this format, whatever the screen's is.
const FORMAT: vk::Format = vk::Format::R8G8B8A8_UNORM;
/// Far longer than any frame takes: after this, the GPU hangs.
const LIMIT: Duration = Duration::from_secs(5);

/// How many pictures there are to draw into, and so how many frames can be on their way.
pub struct Painter<'a> {
    gpu: &'a Gpu,
    size: vk::Extent2D,
    /// The scene, the shrunk picture and the half-blurred one.
    scene: Image,
    small: [Image; 2],
    slots: Vec<Slot>,
    timeline: Timeline,
    submitted: u64,
    /// Nanoseconds for one step of the GPU's clock, and the bits that count. None without a clock.
    clock: Option<(f64, u64)>,
    raw: Raw,
}

/// What one frame uses while the GPU works on it.
struct Slot {
    commands: vk::CommandBuffer,
    shapes: HostBuffer,
    done: Semaphore,
    /// The timeline's value once the frame is finished. 0 before the first one.
    value: u64,
}

/// The plain Vulkan objects, to be destroyed together. `Painter` waits for the GPU before that.
struct Raw {
    device: ash::Device,
    shaders: Vec<vk::ShaderModule>,
    sampler: vk::Sampler,
    set_layout: vk::DescriptorSetLayout,
    layout: vk::PipelineLayout,
    pipelines: Vec<vk::Pipeline>,
    descriptors: vk::DescriptorPool,
    sets: Vec<vk::DescriptorSet>,
    commands: vk::CommandPool,
    queries: vk::QueryPool,
}

impl Drop for Raw {
    fn drop(&mut self) {
        // SAFETY: all of these are this value's own, and the GPU is done with them. Those that
        // were never made are null, which is allowed.
        unsafe {
            for &shader in &self.shaders {
                self.device.destroy_shader_module(shader, None);
            }
            for &pipeline in &self.pipelines {
                self.device.destroy_pipeline(pipeline, None);
            }
            self.device.destroy_pipeline_layout(self.layout, None);
            self.device.destroy_descriptor_pool(self.descriptors, None);
            self.device
                .destroy_descriptor_set_layout(self.set_layout, None);
            self.device.destroy_sampler(self.sampler, None);
            self.device.destroy_command_pool(self.commands, None);
            self.device.destroy_query_pool(self.queries, None);
        }
    }
}

// The pipelines, by index.
const SHAPES: usize = 0;
const SHRINK: usize = 1;
const BLUR: usize = 2;
const GLASS: usize = 3;

/// The size of the largest set of push constants, `Pane` in glass.frag.
const CONSTANTS: u32 = 20;
const STAGES: vk::ShaderStageFlags = vk::ShaderStageFlags::from_raw(
    vk::ShaderStageFlags::VERTEX.as_raw() | vk::ShaderStageFlags::FRAGMENT.as_raw(),
);

impl<'a> Painter<'a> {
    /// `format` is that of the pictures for the screen.
    pub fn new(
        gpu: &'a Gpu,
        size: vk::Extent2D,
        format: vk::Format,
        slots: usize,
        shapes: usize,
    ) -> Result<Self> {
        use vk::ImageUsageFlags as Usage;

        let device = gpu.device();
        let usage = Usage::COLOR_ATTACHMENT | Usage::SAMPLED;
        let small = (size.width.div_ceil(4), size.height.div_ceil(4));
        let scene = gpu.image(FORMAT, (size.width, size.height), usage)?;
        let small = [
            gpu.image(FORMAT, small, usage)?,
            gpu.image(FORMAT, small, usage)?,
        ];
        let mut raw = Raw {
            device: device.clone(),
            shaders: Vec::new(),
            sampler: vk::Sampler::null(),
            set_layout: vk::DescriptorSetLayout::null(),
            layout: vk::PipelineLayout::null(),
            pipelines: Vec::new(),
            descriptors: vk::DescriptorPool::null(),
            sets: Vec::new(),
            commands: vk::CommandPool::null(),
            queries: vk::QueryPool::null(),
        };
        make_pipelines(&mut raw, format)?;
        make_sets(&mut raw, &scene, &small)?;

        let info = vk::CommandPoolCreateInfo::default()
            .queue_family_index(gpu.queue_family())
            .flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER);
        // SAFETY: the info lives until the call returns, here and below.
        raw.commands =
            unsafe { device.create_command_pool(&info, None) }.step("vkCreateCommandPool")?;
        let count = u32::try_from(slots).unwrap_or(u32::MAX);
        let info = vk::CommandBufferAllocateInfo::default()
            .command_pool(raw.commands)
            .command_buffer_count(count);
        // SAFETY: the pool is this value's own.
        let commands =
            unsafe { device.allocate_command_buffers(&info) }.step("vkAllocateCommandBuffers")?;

        // SAFETY: the physical device is the instance's.
        let families = unsafe {
            gpu.instance()
                .get_physical_device_queue_family_properties(gpu.physical_device())
        };
        let bits = families[gpu.queue_family() as usize].timestamp_valid_bits;
        let clock = (bits > 0).then(|| {
            let period = f64::from(gpu.properties().limits.timestamp_period);
            (period, u64::MAX >> (64 - bits.min(64)))
        });
        if clock.is_some() {
            let info = vk::QueryPoolCreateInfo::default()
                .query_type(vk::QueryType::TIMESTAMP)
                .query_count(count * 2);
            // SAFETY: as above.
            raw.queries =
                unsafe { device.create_query_pool(&info, None) }.step("vkCreateQueryPool")?;
        }

        let slots = commands.into_iter().map(|commands| {
            let bytes = (shapes * size_of::<Shape>()).max(1);
            Ok(Slot {
                commands,
                shapes: gpu.host_buffer(bytes, vk::BufferUsageFlags::VERTEX_BUFFER, false)?,
                done: gpu.semaphore()?,
                value: 0,
            })
        });
        Ok(Self {
            slots: slots.collect::<Result<_>>()?,
            gpu,
            size,
            scene,
            small,
            timeline: gpu.timeline()?,
            submitted: 0,
            clock,
            raw,
        })
    }

    /// Waits until the slot's last frame is finished, and tells how long the GPU took for it.
    pub fn finish(&self, slot: usize) -> Result<Option<Duration>> {
        let value = self.slots[slot].value;
        if !self.timeline.wait(value, LIMIT)? {
            let text = format!("the GPU did not finish frame {value} in {LIMIT:?}");
            return Err(Error::new("wait for the GPU", text));
        }
        let Some((period, mask)) = self.clock.filter(|_| value > 0) else {
            return Ok(None);
        };
        let mut times = [0_u64; 2];
        // SAFETY: the pool has two queries for each slot, written by the finished frame.
        unsafe {
            self.gpu.device().get_query_pool_results(
                self.raw.queries,
                slot as u32 * 2,
                &mut times,
                vk::QueryResultFlags::TYPE_64 | vk::QueryResultFlags::WAIT,
            )
        }
        .step("vkGetQueryPoolResults")?;
        let steps = times[1].wrapping_sub(times[0]) & mask;
        Ok(Some(Duration::from_nanos((steps as f64 * period) as u64)))
    }

    /// Starts drawing the scene into `target`. The slot's last frame must be finished. With
    /// `fence`, returns a sync file that tells when this one is; `None` if it is already.
    pub fn draw(
        &mut self,
        slot: usize,
        target: &SharedImage,
        scene: &Scene,
        fence: bool,
    ) -> Result<Option<OwnedFd>> {
        let device = self.gpu.device();
        let used = &mut self.slots[slot];
        let bytes = used.shapes.bytes();
        let room = bytes.len() / size_of::<Shape>();
        let count = scene.shapes.len().min(room);
        for (to, shape) in bytes
            .chunks_exact_mut(size_of::<Shape>())
            .zip(&scene.shapes)
        {
            to.copy_from_slice(&shape.bytes());
        }

        let begin = vk::CommandBufferBeginInfo::default()
            .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);
        // SAFETY: the GPU is done with the slot. The commands use objects that live as long as
        // this painter, which waits for the GPU before it goes, and `target`, which the caller
        // keeps until the frame is finished.
        unsafe {
            device
                .begin_command_buffer(used.commands, &begin)
                .step("vkBeginCommandBuffer")?;
        }
        self.record(slot, target, scene, count);
        let used = &mut self.slots[slot];
        // SAFETY: it is being recorded.
        unsafe { device.end_command_buffer(used.commands) }.step("vkEndCommandBuffer")?;

        self.submitted += 1;
        let commands = [vk::CommandBufferSubmitInfo::default().command_buffer(used.commands)];
        let signal = |semaphore, value| {
            vk::SemaphoreSubmitInfo::default()
                .semaphore(semaphore)
                .value(value)
                .stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)
        };
        let signals = [
            signal(self.timeline.raw(), self.submitted),
            signal(used.done.raw(), 0),
        ];
        // The second one only if it is taken out again below.
        let signals = &signals[..if fence { 2 } else { 1 }];
        let submit = [vk::SubmitInfo2::default()
            .command_buffer_infos(&commands)
            .signal_semaphore_infos(signals)];
        // SAFETY: the queue is locked; all that is submitted lives until the frame is finished.
        unsafe { device.queue_submit2(*self.gpu.queue(), &submit, vk::Fence::null()) }
            .step("vkQueueSubmit2")?;
        used.value = self.submitted;
        if !fence {
            return Ok(None);
        }
        // SAFETY: the submission above signals the semaphore, and nothing waits for it.
        unsafe { used.done.export_sync_file() }
    }

    fn record(&self, slot: usize, target: &SharedImage, scene: &Scene, count: usize) {
        use vk::{AccessFlags2 as Access, ImageLayout as Layout, PipelineStageFlags2 as Stage};

        let device = self.gpu.device();
        let used = &self.slots[slot];
        let commands = used.commands;
        let query = slot as u32 * 2;
        // Before drawing, what was in the picture is dropped. After, shaders read it.
        let barrier = |image: &Image, before: bool| {
            let barrier = vk::ImageMemoryBarrier2::default()
                .image(image.raw())
                .subresource_range(image.whole());
            let barriers = [if before {
                barrier
                    .src_stage_mask(Stage::FRAGMENT_SHADER | Stage::COLOR_ATTACHMENT_OUTPUT)
                    .dst_stage_mask(Stage::COLOR_ATTACHMENT_OUTPUT)
                    .dst_access_mask(Access::COLOR_ATTACHMENT_WRITE)
                    .new_layout(Layout::COLOR_ATTACHMENT_OPTIMAL)
            } else {
                barrier
                    .src_stage_mask(Stage::COLOR_ATTACHMENT_OUTPUT)
                    .src_access_mask(Access::COLOR_ATTACHMENT_WRITE)
                    .dst_stage_mask(Stage::FRAGMENT_SHADER)
                    .dst_access_mask(Access::SHADER_SAMPLED_READ)
                    .old_layout(Layout::COLOR_ATTACHMENT_OPTIMAL)
                    .new_layout(Layout::SHADER_READ_ONLY_OPTIMAL)
            }];
            let info = vk::DependencyInfo::default().image_memory_barriers(&barriers);
            // SAFETY: `commands` is being recorded, and the image is this GPU's.
            unsafe { device.cmd_pipeline_barrier2(commands, &info) };
        };
        let pass = |view, size, set: Option<usize>, pipeline: usize, constants: &[u8], draw| {
            self.pass(commands, view, size, set, pipeline, constants, draw);
        };
        let triangle = (3, 1);

        // SAFETY: `commands` is being recorded, outside of rendering; the pool has these queries.
        unsafe {
            if self.clock.is_some() {
                device.cmd_reset_query_pool(commands, self.raw.queries, query, 2);
                device.cmd_write_timestamp2(commands, Stage::TOP_OF_PIPE, self.raw.queries, query);
            }
            device.cmd_bind_vertex_buffers(commands, 0, &[used.shapes.raw()], &[0]);
        }
        barrier(&self.scene, true);
        let size = [self.size.width as f32, self.size.height as f32];
        let shapes = (4, count as u32);
        let constants = floats(size);
        let constants = constants.as_flattened();
        pass(
            self.scene.view(),
            self.size,
            None,
            SHAPES,
            constants,
            shapes,
        );
        barrier(&self.scene, false);

        let [first, second] = &self.small;
        barrier(first, true);
        pass(first.view(), first.size(), Some(0), SHRINK, &[], triangle);
        barrier(first, false);
        for (from, to, set, direction) in [(first, second, 1, [1, 0]), (second, first, 2, [0, 1])] {
            debug_assert!(from.size() == to.size());
            barrier(to, true);
            let mut constants = [0; 16];
            constants[..4].copy_from_slice(&i32::to_ne_bytes(direction[0]));
            constants[4..8].copy_from_slice(&i32::to_ne_bytes(direction[1]));
            constants[8..12].copy_from_slice(&scene.blur.to_ne_bytes());
            constants[12..].copy_from_slice(&scene.falloff().to_ne_bytes());
            pass(to.view(), to.size(), Some(set), BLUR, &constants, triangle);
            barrier(to, false);
        }

        let pane = &scene.pane;
        let constants = floats([
            pane.centre[0],
            pane.centre[1],
            pane.half[0],
            pane.half[1],
            pane.radius,
        ]);
        // SAFETY: `commands` is being recorded for the target's GPU, outside of rendering.
        unsafe { target.start_drawing(commands) };
        pass(
            target.view(),
            self.size,
            Some(3),
            GLASS,
            constants.as_flattened(),
            triangle,
        );
        // SAFETY: as above, and it was started just before.
        unsafe { target.finish_drawing(commands) };
        if self.clock.is_some() {
            // SAFETY: as above.
            unsafe {
                device.cmd_write_timestamp2(
                    commands,
                    Stage::ALL_COMMANDS,
                    self.raw.queries,
                    query + 1,
                );
            }
        }
    }

    /// Draws over the whole of one picture.
    #[allow(clippy::too_many_arguments)]
    fn pass(
        &self,
        commands: vk::CommandBuffer,
        view: vk::ImageView,
        size: vk::Extent2D,
        set: Option<usize>,
        pipeline: usize,
        constants: &[u8],
        (vertices, instances): (u32, u32),
    ) {
        let device = self.gpu.device();
        let mut colour = vk::RenderingAttachmentInfo::default()
            .image_view(view)
            .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
            .load_op(vk::AttachmentLoadOp::DONT_CARE)
            .store_op(vk::AttachmentStoreOp::STORE);
        if pipeline == SHAPES {
            let [red, green, blue] = BACKGROUND;
            colour = colour
                .load_op(vk::AttachmentLoadOp::CLEAR)
                .clear_value(vk::ClearValue {
                    color: vk::ClearColorValue {
                        float32: [red, green, blue, 1.0],
                    },
                });
        }
        let colours = [colour];
        let area = vk::Rect2D::default().extent(size);
        let rendering = vk::RenderingInfo::default()
            .render_area(area)
            .layer_count(1)
            .color_attachments(&colours);
        let viewport = vk::Viewport {
            width: size.width as f32,
            height: size.height as f32,
            max_depth: 1.0,
            ..Default::default()
        };
        // SAFETY: `commands` is being recorded, outside of rendering. The view, the pipeline and
        // the set are this painter's, or the target's, and fit each other.
        unsafe {
            device.cmd_begin_rendering(commands, &rendering);
            device.cmd_bind_pipeline(
                commands,
                vk::PipelineBindPoint::GRAPHICS,
                self.raw.pipelines[pipeline],
            );
            device.cmd_set_viewport(commands, 0, &[viewport]);
            device.cmd_set_scissor(commands, 0, &[area]);
            if let Some(set) = set {
                device.cmd_bind_descriptor_sets(
                    commands,
                    vk::PipelineBindPoint::GRAPHICS,
                    self.raw.layout,
                    0,
                    &self.raw.sets[set..=set],
                    &[],
                );
            }
            if !constants.is_empty() {
                device.cmd_push_constants(commands, self.raw.layout, STAGES, 0, constants);
            }
            device.cmd_draw(commands, vertices, instances, 0, 0);
            device.cmd_end_rendering(commands);
        }
    }
}

impl Drop for Painter<'_> {
    fn drop(&mut self) {
        // SAFETY: a plain wait. If the GPU is lost, it no longer uses anything either.
        let _ = unsafe { self.gpu.device().device_wait_idle() };
    }
}

impl Shape {
    fn bytes(&self) -> [u8; size_of::<Self>()] {
        let Self {
            centre,
            half,
            colour,
            radius,
        } = self;
        let mut bytes = [0; size_of::<Self>()];
        let all = [centre, half, &colour[..], std::slice::from_ref(radius)];
        for (to, from) in bytes.chunks_exact_mut(4).zip(all.into_iter().flatten()) {
            to.copy_from_slice(&from.to_ne_bytes());
        }
        bytes
    }
}

fn floats<const N: usize>(values: [f32; N]) -> [[u8; 4]; N] {
    values.map(f32::to_ne_bytes)
}

fn make_pipelines(raw: &mut Raw, target: vk::Format) -> Result<()> {
    let device = raw.device.clone();
    // The shaders read single pixels, so how the sampler filters does not matter.
    let info = vk::SamplerCreateInfo::default()
        .address_mode_u(vk::SamplerAddressMode::CLAMP_TO_EDGE)
        .address_mode_v(vk::SamplerAddressMode::CLAMP_TO_EDGE);
    // SAFETY: the infos live until the calls return, here and below.
    raw.sampler = unsafe { device.create_sampler(&info, None) }.step("vkCreateSampler")?;
    let samplers = [raw.sampler];
    let bindings = [0, 1].map(|binding| {
        vk::DescriptorSetLayoutBinding::default()
            .binding(binding)
            .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
            .descriptor_count(1)
            .stage_flags(vk::ShaderStageFlags::FRAGMENT)
            .immutable_samplers(&samplers)
    });
    let info = vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings);
    // SAFETY: as above.
    raw.set_layout = unsafe { device.create_descriptor_set_layout(&info, None) }
        .step("vkCreateDescriptorSetLayout")?;
    let sets = [raw.set_layout];
    let constants = [vk::PushConstantRange::default()
        .stage_flags(STAGES)
        .size(CONSTANTS)];
    let info = vk::PipelineLayoutCreateInfo::default()
        .set_layouts(&sets)
        .push_constant_ranges(&constants);
    // SAFETY: as above.
    raw.layout =
        unsafe { device.create_pipeline_layout(&info, None) }.step("vkCreatePipelineLayout")?;

    let mut shader = |code: &[u8]| -> Result<vk::ShaderModule> {
        let words = ash::util::read_spv(&mut Cursor::new(code)).step("read a shader")?;
        let info = vk::ShaderModuleCreateInfo::default().code(&words);
        // SAFETY: as above; the code passed spirv-val when it was compiled.
        let shader =
            unsafe { device.create_shader_module(&info, None) }.step("vkCreateShaderModule")?;
        raw.shaders.push(shader);
        Ok(shader)
    };
    let shape = shader(include_bytes!("../shaders/shape.vert.spv"))?;
    let full = shader(include_bytes!("../shaders/full.vert.spv"))?;
    let stages = [
        (
            shape,
            shader(include_bytes!("../shaders/shape.frag.spv"))?,
            FORMAT,
        ),
        (
            full,
            shader(include_bytes!("../shaders/shrink.frag.spv"))?,
            FORMAT,
        ),
        (
            full,
            shader(include_bytes!("../shaders/blur.frag.spv"))?,
            FORMAT,
        ),
        (
            full,
            shader(include_bytes!("../shaders/glass.frag.spv"))?,
            target,
        ),
    ];
    for (index, (vertex, fragment, format)) in stages.into_iter().enumerate() {
        let pipeline = make_pipeline(raw, index == SHAPES, vertex, fragment, format)?;
        raw.pipelines.push(pipeline);
    }
    Ok(())
}

fn make_pipeline(
    raw: &Raw,
    shapes: bool,
    vertex: vk::ShaderModule,
    fragment: vk::ShaderModule,
    format: vk::Format,
) -> Result<vk::Pipeline> {
    let stage = |stage, module| {
        vk::PipelineShaderStageCreateInfo::default()
            .stage(stage)
            .module(module)
            .name(c"main")
    };
    let stages = [
        stage(vk::ShaderStageFlags::VERTEX, vertex),
        stage(vk::ShaderStageFlags::FRAGMENT, fragment),
    ];
    let buffers = [vk::VertexInputBindingDescription {
        binding: 0,
        stride: size_of::<Shape>() as u32,
        input_rate: vk::VertexInputRate::INSTANCE,
    }];
    // `Shape`, as shape.vert reads it.
    let vec4 = vk::Format::R32G32B32A32_SFLOAT;
    let attributes = [(0, vec4, 0), (1, vec4, 16), (2, vk::Format::R32_SFLOAT, 32)];
    let attributes =
        attributes.map(
            |(location, format, offset)| vk::VertexInputAttributeDescription {
                location,
                binding: 0,
                format,
                offset,
            },
        );
    let mut input = vk::PipelineVertexInputStateCreateInfo::default();
    let mut assembly = vk::PipelineInputAssemblyStateCreateInfo::default()
        .topology(vk::PrimitiveTopology::TRIANGLE_LIST);
    let mut blend = vk::PipelineColorBlendAttachmentState::default()
        .color_write_mask(vk::ColorComponentFlags::RGBA);
    if shapes {
        input = input
            .vertex_binding_descriptions(&buffers)
            .vertex_attribute_descriptions(&attributes);
        assembly = assembly.topology(vk::PrimitiveTopology::TRIANGLE_STRIP);
        // The shader has already multiplied the colour with alpha.
        blend = blend
            .blend_enable(true)
            .src_color_blend_factor(vk::BlendFactor::ONE)
            .dst_color_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
            .src_alpha_blend_factor(vk::BlendFactor::ONE)
            .dst_alpha_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA);
    }
    let viewport = vk::PipelineViewportStateCreateInfo::default()
        .viewport_count(1)
        .scissor_count(1);
    let raster = vk::PipelineRasterizationStateCreateInfo::default().line_width(1.0);
    let samples = vk::PipelineMultisampleStateCreateInfo::default()
        .rasterization_samples(vk::SampleCountFlags::TYPE_1);
    let blends = [blend];
    let blend = vk::PipelineColorBlendStateCreateInfo::default().attachments(&blends);
    let dynamic = [vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR];
    let dynamic = vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&dynamic);
    let formats = [format];
    let mut rendering =
        vk::PipelineRenderingCreateInfo::default().color_attachment_formats(&formats);
    let info = [vk::GraphicsPipelineCreateInfo::default()
        .stages(&stages)
        .vertex_input_state(&input)
        .input_assembly_state(&assembly)
        .viewport_state(&viewport)
        .rasterization_state(&raster)
        .multisample_state(&samples)
        .color_blend_state(&blend)
        .dynamic_state(&dynamic)
        .layout(raw.layout)
        .push_next(&mut rendering)];
    // SAFETY: the infos live until the call returns.
    let made = unsafe {
        raw.device
            .create_graphics_pipelines(vk::PipelineCache::null(), &info, None)
    };
    // On failure there is no pipeline to destroy: only one was asked for.
    made.map(|pipelines| pipelines[0])
        .map_err(|(_, error)| error)
        .step("vkCreateGraphicsPipelines")
}

/// One set for each pass that reads pictures.
fn make_sets(raw: &mut Raw, scene: &Image, small: &[Image; 2]) -> Result<()> {
    let device = &raw.device;
    let [first, second] = small;
    let reads = [
        [scene, scene],
        [first, first],
        [second, second],
        [scene, first],
    ];
    let count = reads.len() as u32;
    let sizes = [vk::DescriptorPoolSize {
        ty: vk::DescriptorType::COMBINED_IMAGE_SAMPLER,
        descriptor_count: count * 2,
    }];
    let info = vk::DescriptorPoolCreateInfo::default()
        .max_sets(count)
        .pool_sizes(&sizes);
    // SAFETY: the infos live until the calls return, here and below.
    raw.descriptors =
        unsafe { device.create_descriptor_pool(&info, None) }.step("vkCreateDescriptorPool")?;
    let layouts = [raw.set_layout; 4];
    let info = vk::DescriptorSetAllocateInfo::default()
        .descriptor_pool(raw.descriptors)
        .set_layouts(&layouts);
    // SAFETY: as above.
    raw.sets =
        unsafe { device.allocate_descriptor_sets(&info) }.step("vkAllocateDescriptorSets")?;
    for (&set, images) in raw.sets.iter().zip(reads) {
        let images = images.map(|image| {
            vk::DescriptorImageInfo::default()
                .image_view(image.view())
                .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
        });
        let write = [vk::WriteDescriptorSet::default()
            .dst_set(set)
            .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
            .image_info(&images)];
        // SAFETY: the set is new, with two such bindings one after the other.
        unsafe { device.update_descriptor_sets(&write, &[]) };
    }
    Ok(())
}
