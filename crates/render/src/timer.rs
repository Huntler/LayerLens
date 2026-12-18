//! GPU timing of viewport frames with timestamp queries, read back without stalling.
//!
//! Timing on the CPU (submit to `on_submitted_work_done`) is not usable for pacing in an app: wgpu delivers that
//! callback at a later submit or poll, so under vsync every measurement is at least one frame interval long.
//! Timestamps measure the passes themselves.
//!
//! Each frame in flight has its own query set. It is resolved in a later submission, once the frame's work is
//! done: resolving in the frame's own command buffer read the previous frame's values on Metal.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// Query slots per frame: trace begin and end, filter begin and end.
const QUERIES: u32 = 4;
const BYTES: u64 = QUERIES as u64 * 8;
/// Frames timed at once; frames beyond that go untimed.
const SLOTS: usize = 4;

/// The first query of the trace pass and of the filter pass.
pub(crate) const TRACE: u32 = 0;
pub(crate) const FILTER: u32 = 2;

/// What a timed frame did, and how far its readback got.
#[derive(Clone)]
struct Frame<T> {
    tag: T,
    trace: bool,
    filter: bool,
    /// The frame's GPU work is done.
    gpu_done: Arc<AtomicBool>,
    /// The readback mapping finished (`ok`: successfully).
    mapped: Arc<AtomicBool>,
    ok: Arc<AtomicBool>,
}

enum State<T> {
    Free,
    /// Timestamps written by a submitted frame.
    Running(Frame<T>),
    /// Resolved and being mapped.
    Mapping(Frame<T>),
}

struct Slot<T> {
    set: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    readback: wgpu::Buffer,
    state: State<T>,
}

/// Per-frame GPU timing, tagged with what the frame did.
pub(crate) struct Timer<T> {
    slots: Vec<Slot<T>>,
    period_ns: f32,
}

impl<T: Copy + Send + 'static> Timer<T> {
    /// A timer, or `None` when the device has no timestamp queries.
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Option<Timer<T>> {
        if !device.features().contains(wgpu::Features::TIMESTAMP_QUERY) {
            return None;
        }
        let buffer = |label: &str, usage: wgpu::BufferUsages| {
            device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size: BYTES, usage, mapped_at_creation: false })
        };
        let slots = (0..SLOTS)
            .map(|_| Slot {
                set: device.create_query_set(&wgpu::QuerySetDescriptor { label: Some("ll timer"), ty: wgpu::QueryType::Timestamp, count: QUERIES }),
                resolve: buffer("ll timer resolve", wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC),
                readback: buffer("ll timer readback", wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ),
                state: State::Free,
            })
            .collect();
        Some(Timer { slots, period_ns: queue.get_timestamp_period() })
    }

    /// A free slot for the next frame, if any.
    pub fn begin(&self) -> Option<usize> {
        self.slots.iter().position(|s| matches!(s.state, State::Free))
    }

    /// Timestamp writes into `slot` for a pass starting at query `first` ([`TRACE`] or [`FILTER`]).
    pub fn writes(&self, slot: usize, first: u32) -> wgpu::ComputePassTimestampWrites<'_> {
        wgpu::ComputePassTimestampWrites {
            query_set: &self.slots[slot].set,
            beginning_of_pass_write_index: Some(first),
            end_of_pass_write_index: Some(first + 1),
        }
    }

    /// Marks `slot` as written by the frame just submitted.
    pub fn submitted(&mut self, queue: &wgpu::Queue, slot: usize, tag: T, trace: bool, filter: bool) {
        let f = Frame { tag, trace, filter, gpu_done: Arc::default(), mapped: Arc::default(), ok: Arc::default() };
        let done = f.gpu_done.clone();
        queue.on_submitted_work_done(move || done.store(true, Ordering::Release));
        self.slots[slot].state = State::Running(f);
    }

    /// Resolves the frames whose work is done and returns the ones read back: (tag, trace ms, filter ms), each
    /// `None` when that pass didn't run.
    pub fn collect(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) -> Vec<(T, Option<f32>, Option<f32>)> {
        let mut out = Vec::new();
        for s in &mut self.slots {
            let State::Mapping(f) = &s.state else { continue };
            if !f.mapped.load(Ordering::Acquire) {
                continue;
            }
            let mut ticks: Vec<u64> = Vec::new();
            if f.ok.load(Ordering::Acquire) {
                if let Ok(data) = s.readback.slice(..).get_mapped_range() {
                    ticks = bytemuck::cast_slice::<u8, u64>(&data).to_vec();
                }
                s.readback.unmap();
            }
            let period = self.period_ns;
            let ms = |first: usize| {
                let (a, b) = (*ticks.get(first)?, *ticks.get(first + 1)?);
                (a != 0 && b > a).then(|| (b - a) as f32 * period / 1e6)
            };
            out.push((f.tag, ms(TRACE as usize).filter(|_| f.trace), ms(FILTER as usize).filter(|_| f.filter)));
            s.state = State::Free;
        }
        let ready: Vec<usize> =
            (0..self.slots.len()).filter(|&i| matches!(&self.slots[i].state, State::Running(f) if f.gpu_done.load(Ordering::Acquire))).collect();
        if ready.is_empty() {
            return out;
        }
        let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("ll timer resolve") });
        for &i in &ready {
            let s = &self.slots[i];
            enc.resolve_query_set(&s.set, 0..QUERIES, &s.resolve, 0);
            enc.copy_buffer_to_buffer(&s.resolve, 0, &s.readback, 0, BYTES);
        }
        queue.submit([enc.finish()]);
        for &i in &ready {
            let s = &mut self.slots[i];
            let State::Running(f) = &s.state else { continue };
            let f = f.clone();
            let (mapped, ok) = (f.mapped.clone(), f.ok.clone());
            s.readback.slice(..).map_async(wgpu::MapMode::Read, move |r| {
                ok.store(r.is_ok(), Ordering::Release);
                mapped.store(true, Ordering::Release);
            });
            s.state = State::Mapping(f);
        }
        out
    }
}
